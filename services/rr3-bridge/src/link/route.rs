// SPDX-License-Identifier: Apache-2.0
//! 双向路由：UART↔UDS 的字节搬运、换流与丢弃计数。

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use rr_ipc::transport::uart::Rr3UartConn;

use super::conn::{ExitMsg, Rr3LinkBytes, Rr3LinkSlot, CHUNK, WAIT_SLICE, WAIT_SLICE_MS};
use super::stat::{log, rr3_route_discard, rr3_route_fail, rr3_route_recover};

/// 上行线程的运行状态（批682）：当前连接与"丢弃期"标记同一寿命、只归本线程，
/// 收成结构后路由函数不再逐项传参（`cur`/`discarding` 都是状态，不是机制）。
pub(super) struct Rr3UpState {
    /// 当前 UDS 半边与连接代号（无连接 = 上行字节丢弃）。
    cur: Option<(u64, UnixStream)>,
    /// 丢弃期标记：用于"进入丢弃期"只打一行（恢复点由 `rr3_route_recover` 清）。
    discarding: bool,
}

impl Rr3UpState {
    fn new() -> Self {
        Self {
            cur: None,
            discarding: false,
        }
    }
}

/// 上行线程：UART 读（带零读拍）→ UDS 写；UDS 未就绪/断链时丢弃 + 计数（不缓冲）。
/// 循环序刻意为"读 → 换流 → 路由"：换流放在读之后、路由之前，读阻塞期间新到的
/// UDS 连接在本轮就生效——不会把字节写进已经死掉的旧流（丢字节 = 帧撕裂 = 哨兵
/// 超时重启，能自愈但能不丢就不丢）。
/// 读走 [`Rr3UartConn::rr3_read_timeout`] 的零读拍（批654）：每 [`WAIT_SLICE_MS`]
/// 醒一次查链路收兵旗——写侧停读显形（`UartDead`）后旧读手必须能退场，否则重开
/// 设备时同一设备会出现两个读者分食字节流。
pub(super) fn upstream_loop(
    mut rx: Rr3UartConn,
    new_sink: Rr3LinkSlot,
    link_stop: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    bytes: Arc<Rr3LinkBytes>,
    exit: mpsc::Sender<ExitMsg>,
) {
    let mut buf = [0u8; CHUNK];
    let mut st = Rr3UpState::new();
    loop {
        let Some(n) = upstream_read(&mut rx, &mut buf, &link_stop, &exit) else {
            return;
        };
        if n == 0 {
            continue; // 零读拍：此刻无数据（非 EOF），回环查收兵旗
        }
        rr3_up_swap(&mut st, &new_sink);
        let ok = upstream_route(&mut st, &buf[..n], n, &dropped, &exit);
        bytes.up.fetch_add(ok as u64, Ordering::Relaxed);
    }
}

/// 换流：交接槽里的新连接顶掉当前句柄（无新连接则沿用旧句柄）。
fn rr3_up_swap(st: &mut Rr3UpState, new_sink: &Rr3LinkSlot) {
    if let Some(s) = new_sink.take() {
        st.cur = Some(s);
    }
}

/// 读一拍：`Some(0)` = 零读拍（无数据，非 EOF）；`Some(n)` = 有字节；
/// `None` = 收兵或断链（断链已报 `UartDead`）。
fn upstream_read(
    rx: &mut Rr3UartConn,
    buf: &mut [u8],
    link_stop: &AtomicBool,
    exit: &mpsc::Sender<ExitMsg>,
) -> Option<usize> {
    if link_stop.load(Ordering::SeqCst) {
        return None;
    }
    match rx.rr3_read_timeout(buf, WAIT_SLICE_MS) {
        Ok(n) => Some(n),
        Err(e) => {
            let _ = exit.send(ExitMsg::UartDead(format!("上行读失败: {e}")));
            None
        }
    }
}

/// 一块的去向：有连接写 UDS（写失败转丢弃计数并报 UdsDead），无连接计入丢弃。
/// 返回成功写出的字节数（0 = 丢弃或写失败），供链路收口摘要累计。
/// 两个状态位按字段拆借（`cur` 与 `discarding` 各借各的）：写句柄还活着时
/// 恢复点日志也要能改丢弃期标记——整结构借会被借用检查挡住。
fn upstream_route(
    st: &mut Rr3UpState,
    chunk: &[u8],
    n: usize,
    dropped: &AtomicU64,
    exit: &mpsc::Sender<ExitMsg>,
) -> usize {
    let Rr3UpState { cur, discarding } = st;
    let Some((gen, s)) = cur.as_mut() else {
        rr3_route_discard(n, dropped, discarding);
        return 0;
    };
    rr3_route_recover(discarding, dropped);
    if let Err(e) = s.write_all(chunk) {
        rr3_route_fail(*gen, e, n, dropped, exit);
        *cur = None;
        return 0;
    }
    n
}

/// 下行线程：UDS 读（阻塞）→ UART 写；无连接时按 [`WAIT_SLICE`] 轮询交接槽。
/// 读阻塞可接受的理由见模块注记：rrd 断链以 FIN 及时显形；本端收兵时由
/// `uds_wait` 的 shutdown 唤醒（批666：close dup fd 唤不醒它），随后在空闲
/// 拍看见链路停旗退场。
pub(super) fn downstream_loop(
    mut tx: Rr3UartConn,
    new_src: Rr3LinkSlot,
    stop: Arc<AtomicBool>,
    bytes: Arc<Rr3LinkBytes>,
    exit: mpsc::Sender<ExitMsg>,
) {
    let mut buf = [0u8; CHUNK];
    let mut cur: Option<(u64, UnixStream)> = None;
    loop {
        rr3_down_swap(&mut cur, &new_src);
        if !rr3_down_drive(&mut cur, &mut buf, &mut tx, &stop, &bytes, &exit) {
            return;
        }
    }
}

/// 一拍下行：无连接则等一拍（关停即 false 退场），有连接则推进一块。
/// false = 写失败退场；连接已死只清空 `cur`（下一拍重新等交接槽）。
fn rr3_down_drive(
    cur: &mut Option<(u64, UnixStream)>,
    buf: &mut [u8],
    tx: &mut Rr3UartConn,
    stop: &AtomicBool,
    bytes: &Rr3LinkBytes,
    exit: &mpsc::Sender<ExitMsg>,
) -> bool {
    let Some((gen, stream)) = cur.as_mut() else {
        return !rr3_down_idle(stop);
    };
    match rr3_down_step(*gen, stream, buf, tx, stop, bytes, exit) {
        Some(alive) => alive,
        None => {
            *cur = None;
            true
        }
    }
}

/// 换流：交接槽里的新连接顶掉当前句柄（无新连接则沿用旧句柄）。
fn rr3_down_swap(cur: &mut Option<(u64, UnixStream)>, new_src: &Rr3LinkSlot) {
    if let Some(s) = new_src.take() {
        *cur = Some(s);
    }
}

/// 无连接时等一拍；返回 true = 等待期收到关停，调用方退场。
fn rr3_down_idle(stop: &AtomicBool) -> bool {
    if stop.load(Ordering::SeqCst) {
        return true;
    }
    std::thread::sleep(WAIT_SLICE);
    false
}

/// 下行一块：UDS 读到即写 UART。None = 连接已死（cur 清零）；Some(false) = 写失败退场。
fn rr3_down_step(
    gen: u64,
    stream: &mut UnixStream,
    buf: &mut [u8],
    tx: &mut Rr3UartConn,
    stop: &AtomicBool,
    bytes: &Rr3LinkBytes,
    exit: &mpsc::Sender<ExitMsg>,
) -> Option<bool> {
    let n = match stream.read(buf) {
        Ok(0) => {
            rr3_down_report(gen, stop, "uds 下行 EOF（rrd 侧关闭）".into(), exit);
            return None;
        }
        Ok(n) => n,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::Interrupted {
                return Some(true);
            }
            rr3_down_report(gen, stop, format!("uds 下行读失败: {e}"), exit);
            return None;
        }
    };
    match tx.write_all(&buf[..n]) {
        Ok(()) => {
            bytes.down.fetch_add(n as u64, Ordering::Relaxed);
            Some(true)
        }
        Err(e) => {
            let _ = exit.send(ExitMsg::UartDead(format!("下行写失败: {e}")));
            Some(false)
        }
    }
}

/// 下行断链点名（带连接代号）：收兵期（停旗已置）静默——shutdown 收口造成的
/// 读归零/读错是预期形状，不是 rrd 断链。
fn rr3_down_report(gen: u64, stop: &AtomicBool, why: String, exit: &mpsc::Sender<ExitMsg>) {
    if stop.load(Ordering::SeqCst) {
        return;
    }
    log(&format!("#{gen} {why}"));
    let _ = exit.send(ExitMsg::UdsDead { gen, why });
}
