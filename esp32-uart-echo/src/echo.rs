// SPDX-License-Identifier: Apache-2.0
//! 板级 echo（UART2）：整帧回发、滑窗重同步与静默超时拒收。

use esp_hal::{time::Duration, time::Instant, uart::UartRx, uart::UartTx, Blocking};

use rr_ipc::{Rr3Header, RR3_IPC_HDR_SIZE};

use crate::console::write_all;

/// 夹具 payload 回发上限：先验头后分配，防 64 MiB 声明值吃穿 64 KiB 堆
/// （超限按契约头层合法帧处理：排空线路保持对齐，不回发不崩溃）。
const PAYLOAD_CAP: usize = 8192;

/// 帧内静默超时：帧中途停流即判半帧拒收（runbook ⑤ "short frame"）。
/// 115200 下一字节间隙 ~87µs，50ms 有 500+ 倍余量；注入命令之间的线路静默
/// 远大于它，不会误伤连续流。
const IDLE_TIMEOUT: Duration = Duration::from_millis(50);
// ---------------------------------------------------------------------------
// echo 状态机：滑窗重同步 + 静默超时拒收
// ---------------------------------------------------------------------------

/// 头层错误的日志措辞（runbook ⑤ 样例形状：`reject: bad magic` 等）
fn hdr_err_log(e: rr_ipc::Rr3HdrError) -> &'static str {
    match e {
        rr_ipc::Rr3HdrError::BadMagic { .. } => "reject: bad magic",
        rr_ipc::Rr3HdrError::ReservedNotZero => "reject: reserved not zero",
        rr_ipc::Rr3HdrError::PayloadTooLarge { .. } => "reject: payload too large",
        rr_ipc::Rr3HdrError::TooShort { .. } => "reject: short frame",
    }
}

/// 超限帧排空：头层合法但超出夹具承载，逐字节读完保持线路对齐（契约头层校验
/// 已过，这不是坏帧；只是夹具不回发超大帧）。读完返回 true；超时/读错返回
/// false（对齐已破坏，调用方按重扫处理）。
fn drain_oversize(
    rx: &mut UartRx<'_, Blocking>,
    one: &mut [u8; 1],
    want: usize,
    last_rx: &mut Instant,
    console: &mut UartTx<'_, Blocking>,
) -> bool {
    let mut drained = 0usize;
    while drained < want {
        match rx.read_buffered(one) {
            Ok(0) => {
                if last_rx.elapsed() > IDLE_TIMEOUT {
                    log!(&mut *console, "reject: drain timeout — resync");
                    return false;
                }
            }
            Ok(_) => {
                *last_rx = Instant::now();
                drained += 1;
            }
            Err(_) => {
                log!(&mut *console, "reject: rx error while draining");
                return false;
            }
        }
    }
    true
}

/// 按 payload_len 收满一帧载荷：满帧返回 Some(payload)，半帧（超时/读错）返回
/// None（调用方按对齐破坏处理，不回发）。
fn recv_payload(
    rx: &mut UartRx<'_, Blocking>,
    one: &mut [u8; 1],
    want: usize,
    last_rx: &mut Instant,
    console: &mut UartTx<'_, Blocking>,
) -> Option<alloc::vec::Vec<u8>> {
    let mut payload = alloc::vec![0u8; want];
    let mut got = 0usize;
    while got < want {
        match rx.read_buffered(one) {
            Ok(0) => {
                if last_rx.elapsed() > IDLE_TIMEOUT {
                    log!(&mut *console, "reject: short frame (payload {got}/{want})");
                    return None;
                }
            }
            Ok(_) => {
                payload[got] = one[0];
                got += 1;
                *last_rx = Instant::now();
            }
            Err(_) => {
                log!(&mut *console, "reject: rx error in payload");
                return None;
            }
        }
    }
    Some(payload)
}

/// 整帧回发（raw 字节：收到的 128B 头 + payload），失败打日志（回发失败不拒帧）。
fn echo_frame(
    tx: &mut UartTx<'_, Blocking>,
    hdr: &[u8; RR3_IPC_HDR_SIZE],
    payload: &[u8],
    console: &mut UartTx<'_, Blocking>,
) {
    log!(
        &mut *console,
        "frame received: len={} payload_len={}",
        RR3_IPC_HDR_SIZE + payload.len(),
        payload.len()
    );
    let mut ok = write_all(tx, hdr).is_ok();
    if ok {
        ok = write_all(tx, payload).is_ok();
    }
    if !ok {
        log!(&mut *console, "reject: tx error — echo failed");
    }
}

/// echo 状态机的滚动状态：头累积窗口、静默计时与单字节读缓冲。
struct RxState {
    hdr: [u8; RR3_IPC_HDR_SIZE],
    fill: usize,
    last_rx: Instant,
    one: [u8; 1],
}

/// 行读取与回显循环：逐字节累积 128B 头；magic 不符滑动 1 字节重同步；头非法
/// 滑动 1 字节重扫；payload 按头声明收满后整帧原样回发。
pub(crate) fn echo_loop(
    rx: &mut UartRx<'_, Blocking>,
    tx: &mut UartTx<'_, Blocking>,
    console: &mut UartTx<'_, Blocking>,
) -> ! {
    let mut st = RxState {
        hdr: [0u8; RR3_IPC_HDR_SIZE],
        fill: 0,
        last_rx: Instant::now(),
        one: [0u8; 1],
    };

    loop {
        match rx.read_buffered(&mut st.one) {
            Ok(0) => rx_idle(console, &mut st),
            Ok(_) => {
                let b = st.one[0];
                rx_byte(rx, tx, console, &mut st, b);
            }
            Err(_) => {
                log!(&mut *console, "reject: rx error");
            }
        }
    }
}

/// 线路静默：帧中途停流 = 半帧，按 runbook ⑤ 拒收并复位。
fn rx_idle(console: &mut UartTx<'_, Blocking>, st: &mut RxState) {
    if st.fill > 0 && st.last_rx.elapsed() > IDLE_TIMEOUT {
        log!(
            &mut *console,
            "reject: short frame (got {}/{} header bytes)",
            st.fill,
            RR3_IPC_HDR_SIZE
        );
        st.fill = 0;
    }
}

/// 收到一个字节：推进 128B 头滑窗；前导垃圾/半帧后新帧都能对齐——fill 恰为 4
/// 时校验 magic，不符则丢最旧 1 字节继续滑（下一字节进来又是 fill=4）。
fn rx_byte(
    rx: &mut UartRx<'_, Blocking>,
    tx: &mut UartTx<'_, Blocking>,
    console: &mut UartTx<'_, Blocking>,
    st: &mut RxState,
    b: u8,
) {
    st.last_rx = Instant::now();
    st.hdr[st.fill] = b;
    st.fill += 1;
    if st.fill == 4 && st.hdr[0..4] != rr_ipc::MAGIC.to_le_bytes() {
        st.hdr.copy_within(1..4, 0);
        st.fill = 3;
        return;
    }
    if st.fill < RR3_IPC_HDR_SIZE {
        return;
    }
    st.fill = hdr_done(rx, tx, console, st);
}

/// 128B 头收满：头非法滑动 1 字节重扫；头合法即按声明收载荷或排空超限帧。
fn hdr_done(
    rx: &mut UartRx<'_, Blocking>,
    tx: &mut UartTx<'_, Blocking>,
    console: &mut UartTx<'_, Blocking>,
    st: &mut RxState,
) -> usize {
    match Rr3Header::from_bytes(&st.hdr) {
        Err(e) => {
            log!(&mut *console, "{}, sliding resync", hdr_err_log(e));
            // 已缓冲的 127 字节可能是后续帧的前缀，滑动 1 字节重扫
            st.hdr.copy_within(1..RR3_IPC_HDR_SIZE, 0);
            RR3_IPC_HDR_SIZE - 1
        }
        Ok(h) => {
            frame_body(rx, tx, console, st, h.payload_len as usize);
            0
        }
    }
}

/// 头层合法帧：超出夹具承载则排空线路保持对齐，否则收满载荷整帧回发。
fn frame_body(
    rx: &mut UartRx<'_, Blocking>,
    tx: &mut UartTx<'_, Blocking>,
    console: &mut UartTx<'_, Blocking>,
    st: &mut RxState,
    want: usize,
) {
    if want > PAYLOAD_CAP {
        // 头层合法但超出夹具承载：排空线路保持对齐
        log!(
            &mut *console,
            "reject: payload too large (declared {want}, cap {PAYLOAD_CAP}) — draining"
        );
        // 排空中断（超时/读错）同样按对齐破坏处理：缓冲重扫
        let _ = drain_oversize(rx, &mut st.one, want, &mut st.last_rx, console);
        return;
    }
    if let Some(payload) = recv_payload(rx, &mut st.one, want, &mut st.last_rx, console) {
        echo_frame(tx, &st.hdr, &payload, console);
    }
}
