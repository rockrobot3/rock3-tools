// SPDX-License-Identifier: Apache-2.0
//! 进程生命周期：主循环、链路重开节奏与 UART 开口。
//!
//! 与 `conn` 的分界：本文件只回答"何时开、何时等、何时退"；一条链路内部的
//! 连接交接与数据面线程寿命归 `conn`。断链后的重开节奏在这里定档——退避与
//! 日志限流（[`rr3_link_log_now`]）都属进程级策略，不随链路状态变化。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rr_ipc::transport::uart::Rr3UartConn;

use super::conn::{run_link, sleep_sliced, Backoff, BridgeConfig, LinkOutcome};
use super::stat::{log, rr3_logf};

/// UART 链路最短存活窗：短于此视为"设备在位但恒挂断"（拔线后节点未消失、
/// pty/虚拟串口对端已走），重开走退避。没有这道窗，`run` 会以"开设备→起
/// 双向线程→UartDead"的速度热自旋（批667：连接侧 2s 内可被接受数十次）。
const LINK_MIN_DWELL: Duration = Duration::from_secs(1);
/// UART 下行写窗口（毫秒；与 UDS 写窗口同值 5s）：板停读且内核发送队列满时，
/// 缺省阻塞写会把下行线程永久挂死——`UartDead` 报不出去，桥成僵尸只能人工
/// 重启（与 UDS 侧写窗口同一事故面）。置档后写超时即报 `UartDead`，主线程
/// 关 UDS、收旧读手、重开设备节点。
const UART_WRITE_WAIT_MS: u32 = 5_000;

/// 桥主入口：永不主动返回，直到 SIGTERM/SIGINT（退出码 0）。
/// UART 设备打不开时按退避持续重开（§5.1.5 三态之二的重开半边）。
pub fn run(cfg: BridgeConfig, shutdown: Arc<AtomicBool>) -> u8 {
    log(&format!(
        "rr3-bridge 启动 dev={} baud={} socket={}",
        cfg.uart.display(),
        cfg.baud,
        cfg.socket.display()
    ));
    let mut dwell = Backoff::new();
    let mut short = 0u32;
    loop {
        let full = rr3_link_log_now(short);
        let t0 = Instant::now();
        if rr3_bridge_link(&cfg, &shutdown, full) {
            return shutdown_exit();
        }
        let lived = t0.elapsed();
        if lived >= LINK_MIN_DWELL {
            short = 0;
        } else {
            short = short.saturating_add(1);
        }
        if !rr3_link_dwell(&mut dwell, lived, short, full, &shutdown) {
            return shutdown_exit();
        }
    }
}

/// 重开环打点判据（批676）：连续短命链路的前 3 次全打，其后每 30 次留一条
/// 摘要；活过 [`LINK_MIN_DWELL`] 的正常链路会把计数复位。`short` = 本轮之前
/// 的连续短命次数（0 起）。没有这条时限流，设备恒挂断且节点在位时每个重开
/// 周期（10s 封顶）会打 4 行，约 3.4 万行/天。
fn rr3_link_log_now(short: u32) -> bool {
    short < 3 || (short + 1) % 30 == 0
}

/// 链路断链后的重开节奏：存活不足 [`LINK_MIN_DWELL`] 的链路视为"设备在位但
/// 恒挂断"，按 [`Backoff`] 退避（与 UDS 短命连接同一纪律）；活过窗口视为正常
/// 断链，立即重开并复位退避。`full` 控制本轮是否打点（限流不等于停摆，
/// 退避照走）。返回 false = 等待期收到关停。
fn rr3_link_dwell(
    dwell: &mut Backoff,
    lived: Duration,
    short: u32,
    full: bool,
    shutdown: &AtomicBool,
) -> bool {
    if lived >= LINK_MIN_DWELL {
        dwell.reset();
        return !shutdown.load(Ordering::SeqCst);
    }
    let wait = dwell.next();
    rr3_logf(
        full,
        format!(
            "uart 链路仅存活 {}ms（<{}s，连续第 {short} 次），{}s 后重开（防设备在位恒挂断的空转）",
            lived.as_millis(),
            LINK_MIN_DWELL.as_secs(),
            wait.as_secs()
        ),
    );
    sleep_sliced(wait, shutdown)
}

/// 一轮链路（`true` = 关停收兵）：UART 开口 → 记上线 → 跑到断链或关停。
/// `full` = 本轮的逐行打点是否放行（限流由 [`rr3_link_log_now`] 定档）。
fn rr3_bridge_link(cfg: &BridgeConfig, shutdown: &Arc<AtomicBool>, full: bool) -> bool {
    if shutdown.load(Ordering::SeqCst) {
        return true;
    }
    // —— UART 开口（失败退避重开；开口净化由 Rr3UartConn::open 兜底）——
    let Some((rx, tx)) = rr3_uart_pair(cfg, shutdown) else {
        return true;
    };
    rr3_logf(
        full,
        format!("uart link up dev={} baud={}", cfg.uart.display(), cfg.baud),
    );
    // 返回 = UART 断链（或关停）；关停即收兵，否则由 run 循环重开设备节点。
    run_link(cfg, shutdown, rx, tx, full) == LinkOutcome::Shutdown
}

/// UART 开口循环（三态之二）：失败按退避重开，None = 等待期收到关停。
fn rr3_uart_pair(cfg: &BridgeConfig, shutdown: &AtomicBool) -> Option<(Rr3UartConn, Rr3UartConn)> {
    let mut backoff = Backoff::new();
    loop {
        if shutdown.load(Ordering::SeqCst) {
            return None;
        }
        match open_uart_pair(cfg) {
            Ok(pair) => return Some(pair),
            Err(e) => rr3_uart_retry(e, &mut backoff, shutdown)?,
        }
    }
}

/// 开口失败的一拍：留痕后退避等待；None = 等待期收到关停。
fn rr3_uart_retry(e: std::io::Error, backoff: &mut Backoff, shutdown: &AtomicBool) -> Option<()> {
    log(&format!(
        "uart open 失败（{e}）；{}s 后重开",
        backoff.peek().as_secs()
    ));
    if !sleep_sliced(backoff.next(), shutdown) {
        return None;
    }
    Some(())
}

/// 开一对 rx/tx 句柄（同一设备节点 open 两次，读/写分体——模块注记的理由）。
/// 档位合法性已由 CLI 解析期校验；open_with_baud 内部同表再校一次。写句柄定档
/// 下行写窗口（见 [`UART_WRITE_WAIT_MS`]）；读句柄不定档——读侧由零读拍驱动
/// （见 `WAIT_SLICE_MS`），阻塞语义不受影响。
fn open_uart_pair(cfg: &BridgeConfig) -> std::io::Result<(Rr3UartConn, Rr3UartConn)> {
    let rx = Rr3UartConn::open_with_baud(&cfg.uart, cfg.baud)?;
    match Rr3UartConn::open_with_baud(&cfg.uart, cfg.baud) {
        Ok(mut tx) => {
            tx.rr3_wr_timeout_ms(UART_WRITE_WAIT_MS);
            Ok((rx, tx))
        }
        Err(e) => {
            drop(rx); // 归还已开的 rx，不留下半开的设备
            Err(e)
        }
    }
}

/// 关停收尾（§5.1.5：逐条关 UDS → 释放 UART 设备节点 → 退出码 0）。
/// fd 的生命周期都在 RAII 句柄里（UnixStream/Rr3UartConn drop 即 close），
/// 主循环各 return 路径的 drop 顺序天然是"先 UDS 后 UART"；这里只打行 + 定码。
fn shutdown_exit() -> u8 {
    log("收到关停信号：逐条关 UDS，释放 UART 设备节点，退出");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 重开环限流判据（批676）：前 3 次全打、第 30/60… 次留摘要，其余静默。
    #[test]
    fn link_log_now() {
        assert!(rr3_link_log_now(0) && rr3_link_log_now(1) && rr3_link_log_now(2));
        assert!(!rr3_link_log_now(3) && !rr3_link_log_now(28));
        assert!(rr3_link_log_now(29), "第 30 次留一条摘要");
        assert!(!rr3_link_log_now(30));
        assert!(rr3_link_log_now(59), "第 60 次留一条摘要");
    }
}
