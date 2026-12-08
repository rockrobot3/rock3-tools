// SPDX-License-Identifier: Apache-2.0
//! UDS 接链/看守面：attach、等待结局、交接与断链退避重连。
//!
//! 只处理上下游 UDS 半边与等待语义；UART 开路与线程编排留在父模块。

use super::super::stat::{log, log_connected, rr3_log_gate, rr3_logf};
use super::*;

/// 一条已交接的 UDS 连接（kill 半边归主线程）；`gen` 是连接代号，看守据此
/// 丢弃旧代残留消息。
pub(super) struct Rr3UdsConn {
    kill: UnixStream,
    at: Instant,
    gen: u64,
}

/// 看守结局：UDS 断链重连 / UART 断链重开 / 关停。
pub(super) enum WaitOutcome {
    Reconnect,
    UartDead,
    Shutdown,
}

/// UDS 接链（三态之一：未就绪退避重试；上行丢弃计数在涨）：写窗口 → 三半边
/// 克隆 → 交接。返回 None = 等待期收到关停。
pub(super) fn uds_attach(ctl: &Rr3LinkCtl, gen: u64) -> Option<Rr3UdsConn> {
    loop {
        let (stream, waited) = connect_with_backoff(&ctl.cfg.socket, ctl.shutdown)?;
        // 写向窗口必须在交接前设好：这是阻塞写面的唯一上界（见常量注记）。
        let Some(stream) = rr3_uds_ready(stream) else {
            continue;
        };
        let at = Instant::now();
        log_connected(&ctl.cfg.socket, waited, ctl.dropped, gen);
        let Some((wr, rd)) = rr3_uds_halves(&stream) else {
            continue;
        };
        // 三个半边：wr→上行线程、rd→下行线程、kill 留主线程（断链时先行闭合，
        // 把还阻塞在旧流上的线程及时放出来）。
        rr3_uds_handoff(ctl.sink, ctl.src, gen, wr, rd);
        return Some(Rr3UdsConn {
            kill: stream,
            at,
            gen,
        });
    }
}

/// 三半边交接：wr/rd 入槽（上行槽顶掉旧连接时留痕）。
fn rr3_uds_handoff(
    sink: &Rr3LinkSlot,
    src: &Rr3LinkSlot,
    gen: u64,
    wr: UnixStream,
    rd: UnixStream,
) {
    if sink.put(gen, wr).is_some() {
        log("uds 上行交接：顶掉上一条未接手连接，旧句柄即刻关闭");
    }
    src.put(gen, rd);
}

/// 交接前的写向窗口就位（设置失败打日志后重试，返回 None）。
fn rr3_uds_ready(stream: UnixStream) -> Option<UnixStream> {
    match stream.set_write_timeout(Some(UDS_WRITE_TIMEOUT)) {
        Ok(()) => Some(stream),
        Err(e) => {
            log(&format!("uds 写超时设置失败（{e}）；重试"));
            None
        }
    }
}

/// 上行/下行两个半边克隆（任一失败即重连；已克隆的句柄随返回 None 关闭）。
fn rr3_uds_halves(stream: &UnixStream) -> Option<(UnixStream, UnixStream)> {
    let wr = rr3_uds_clone(stream)?;
    let rd = rr3_uds_clone(stream)?;
    Some((wr, rd))
}

/// 克隆一个半边；失败点名后按"重试"处理（None）。
fn rr3_uds_clone(stream: &UnixStream) -> Option<UnixStream> {
    match stream.try_clone() {
        Ok(s) => Some(s),
        Err(e) => {
            log(&format!("uds clone 失败（{e}）；重试"));
            None
        }
    }
}

/// 看守线程消息：UDS 断链重连 / UART 断链重开 / 关停。断链时先 shutdown
/// kill 半边，把还阻塞在旧流上的对端线程及时放出来。
pub(super) fn uds_wait(
    exit_rx: &mpsc::Receiver<ExitMsg>,
    ctl: &Rr3LinkCtl,
    conn: Rr3UdsConn,
    dwell: &mut Backoff,
) -> WaitOutcome {
    loop {
        if ctl.shutdown.load(Ordering::SeqCst) {
            return WaitOutcome::Shutdown;
        }
        match exit_rx.recv_timeout(WAIT_SLICE) {
            Ok(msg) => {
                // 旧代消息（收口唤醒的补报）不终结本连接，继续等本代结论。
                if let Some(w) = rr3_wait_msg(msg, &conn, ctl, dwell) {
                    return w;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // 两个线程都已退场 = UART 面没了
                log("uart 断链（收发线程均已退场）；关 UDS，重开设备节点");
                return WaitOutcome::UartDead;
            }
        }
    }
}

/// 一条退出消息的处置；None = 旧代消息（忽略）。`ctl.full` = 本轮逐行打点
/// 放行（重开环限流由 `rr3_log_gate` 定档；退避与收口动作不受影响）。
fn rr3_wait_msg(
    msg: ExitMsg,
    conn: &Rr3UdsConn,
    ctl: &Rr3LinkCtl,
    dwell: &mut Backoff,
) -> Option<WaitOutcome> {
    match msg {
        ExitMsg::UdsDead { gen, why } => {
            if gen != conn.gen {
                log(&format!(
                    "忽略旧连接（#{gen}）的退出消息（当前 #{}）：{why}",
                    conn.gen
                ));
                return None;
            }
            rr3_uds_shutdown(&conn.kill);
            if !uds_retire(
                conn.gen,
                &why,
                conn.at.elapsed(),
                dwell,
                ctl.shutdown,
                ctl.full,
            ) {
                return Some(WaitOutcome::Shutdown);
            }
            Some(WaitOutcome::Reconnect)
        }
        ExitMsg::UartDead(why) => {
            rr3_logf(
                ctl.full,
                format!(
                    "uart 断链（{why}）；关 UDS（#{} 存活 {:.1}s），重开设备节点",
                    conn.gen,
                    conn.at.elapsed().as_secs_f64()
                ),
            );
            // 先置停旗再 shutdown：下行线程被唤醒时已看见旗，收口期的零读
            // 不会被误报成"rrd 侧关闭"（批666 的时序洞）。
            ctl.link_stop.store(true, Ordering::SeqCst);
            rr3_uds_shutdown(&conn.kill);
            Some(WaitOutcome::UartDead)
        }
    }
}

/// 断链收口：先 `shutdown` 再关句柄。只 `close` 某一个 dup fd 不改变同一
/// socket 的连接状态——其它 dup 上的阻塞读照旧不醒，下行线程会一直攥着旧
/// 连接与旧设备写句柄（批666 实证：UartDead 后连接侧 10s 不见 EOF）。shutdown
/// 让对端立刻见 EOF、本端阻塞读立刻返回 0。失败只留痕（对端先走时可能
/// `ENOTCONN`，不影响本端关闭）。
fn rr3_uds_shutdown(kill: &UnixStream) {
    let Err(e) = kill.shutdown(std::net::Shutdown::Both) else {
        return;
    };
    // 对端已先走：shutdown 返回 ENOTCONN 是预期形状（断链检测本就从 EOF
    // 起头），不是收口失败——别把正常路径说成故障（批671 实测 macOS 57）。
    if e.kind() != std::io::ErrorKind::NotConnected {
        log(&format!("uds 断链收口失败（{e}）；仍关闭本半边"));
    }
}

/// UDS 断链后的重连前处置：活过 [`UDS_MIN_DWELL`] 的连接视为正常断链（立即
/// 重连并复位退避）；短命连接按指数退避等待。`full` = 逐行打点放行（限流
/// 只压日志，退避照走）。返回 false = 等待期收到关停。
fn uds_retire(
    gen: u64,
    why: &str,
    lived: Duration,
    dwell: &mut Backoff,
    shutdown: &AtomicBool,
    full: bool,
) -> bool {
    if lived >= UDS_MIN_DWELL {
        dwell.reset();
        rr3_logf(
            full,
            format!(
                "uds 断链（{why}）；#{gen} 存活 {:.1}s，保住 UART 走重连",
                lived.as_secs_f64()
            ),
        );
        return true;
    }
    let wait = dwell.next();
    rr3_logf(
        full,
        format!(
            "uds 断链（{why}）；#{gen} 仅存活 {}ms（<{}s），{}s 后重连（防接了就关的空转）",
            lived.as_millis(),
            UDS_MIN_DWELL.as_secs(),
            wait.as_secs()
        ),
    );
    sleep_sliced(wait, shutdown)
}

/// UDS connect（三态之一的退避循环）。返回 (流, 是否经历过退避等待)——
/// "等过" = 至少连败一次（[`log_connected`] 据此附等待期丢弃累计）。
fn connect_with_backoff(socket: &Path, shutdown: &AtomicBool) -> Option<(UnixStream, bool)> {
    let mut backoff = Backoff::new();
    let mut fails = 0u32;
    loop {
        if shutdown.load(Ordering::SeqCst) {
            return None;
        }
        match UnixStream::connect(socket) {
            Ok(s) => return Some((s, fails > 0)),
            Err(e) => rr3_connect_wait(e, &mut backoff, &mut fails, shutdown)?,
        }
    }
}

/// connect 失败的一拍：留痕（连续前 3 次逐条、其后每 30 次一条摘要）后退避
/// 等待；None = 等待期收到关停。限流只压日志：`fails` 照常累计，退避照走。
fn rr3_connect_wait(
    e: std::io::Error,
    backoff: &mut Backoff,
    fails: &mut u32,
    shutdown: &AtomicBool,
) -> Option<()> {
    rr3_logf(
        rr3_log_gate(*fails),
        format!(
            "uds connect 失败（{e}，连续第 {} 次）；{}s 后重试",
            fails.saturating_add(1),
            backoff.peek().as_secs()
        ),
    );
    *fails = fails.saturating_add(1);
    if !sleep_sliced(backoff.next(), shutdown) {
        return None;
    }
    Some(())
}
