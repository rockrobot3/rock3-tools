// SPDX-License-Identifier: Apache-2.0
//! 丢弃统计与日志：上行丢弃累计、恢复点与连接日志。

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

use super::conn::{ExitMsg, Rr3LinkBytes};

pub(super) fn log(msg: &str) {
    eprintln!("[bridge] {msg}");
}

/// 限流打点（批676）：`full` = 本轮逐行放行（档位由 `rr3_log_gate` 定）。
/// 判定收在一处，调用侧不再逐点开 `if`——限流只压日志，退避与控制流照走。
pub(super) fn rr3_logf(full: bool, msg: String) {
    if full {
        log(&msg);
    }
}

/// 稳态重试/重开的打点判据（批676 重开环与批678 重试环共用，单点在此）：
/// 连续前 3 次全打，其后每 30 次留一条摘要。`n` = 本轮之前的连续次数（0 起）。
/// 没有这道限流，设备恒挂断（节点在位）约 3.4 万行/天、设备缺失或 rrd 未起
/// （退避 10s 封顶）约 8.6k 行/天；限流只压日志，退避与控制流照走。
pub(super) fn rr3_log_gate(n: u32) -> bool {
    n < 3 || n.saturating_add(1) % 30 == 0
}

/// 连接日志（带连接代号；等待过退避时带丢弃累计——运维据它判断"看起来在跑"
/// 是否真在跑，并能把后续断链行按代号对回本连接）。
pub(super) fn log_connected(socket: &Path, waited: bool, dropped: &AtomicU64, gen: u64) {
    let tail = if waited {
        format!(
            "（等待期上行丢弃 {} 字节，未缓冲）",
            dropped.load(Ordering::Relaxed)
        )
    } else {
        String::new()
    };
    log(&format!("uds connected #{gen} {}{tail}", socket.display()));
}

/// 写失败收口：计丢弃、留痕、报 UdsDead（带连接代号，看守据此丢弃旧代消息）。
pub(super) fn rr3_route_fail(
    gen: u64,
    e: std::io::Error,
    n: usize,
    dropped: &AtomicU64,
    exit: &mpsc::Sender<ExitMsg>,
) {
    let _ = dropped.fetch_add(n as u64, Ordering::Relaxed);
    log(&format!(
        "uds 上行写出失败（{e}，#{gen}）：本块 {n} 字节丢弃，改入丢弃计数"
    ));
    let _ = exit.send(ExitMsg::UdsDead {
        gen,
        why: "上行写出失败".into(),
    });
}

/// 链路收口摘要（批675）：只计成功投递的整块字节，丢弃另计——现场据此区分
/// "板面静默"（上行为 0）与"rrd 未接手"（丢弃在涨）。纯格式化，便于单测。
pub(super) fn rr3_link_sum(bytes: &Rr3LinkBytes, dropped: &AtomicU64) -> String {
    format!(
        "链路收口：上行 {} B / 下行 {} B / 丢弃 {} B",
        bytes.up.load(Ordering::Relaxed),
        bytes.down.load(Ordering::Relaxed),
        dropped.load(Ordering::Relaxed)
    )
}

/// 丢弃期结束的恢复点：必须报累计（运维据它判断"看起来在跑"是否真在跑）。
pub(super) fn rr3_route_recover(discarding: &mut bool, dropped: &AtomicU64) {
    if *discarding {
        *discarding = false;
        log(&format!(
            "uds 上行恢复：此前丢弃累计 {} 字节（帧撕裂面由哨兵超时自愈）",
            dropped.load(Ordering::Relaxed)
        ));
    }
}

/// 丢弃期上报窗（字节，批681）：每跨过一个窗口留一行累计。4KiB 窗口在
/// 60fps×~64B 的板面流下约 1 行/s（rrd 停机 10 分钟 ≈550 行）；64KiB
/// ≈18s 一行，累计值仍连续可读。进入丢弃期与恢复点两行不受此窗影响
/// （那是状态沿，各只打一次）。
const DISCARD_REPORT_BYTES: u64 = 64 * 1024;

/// 丢弃上报判据（纯函数）：本块跨过窗口边界即报一次。`total` = 含本块的
/// 累计丢弃字节（调用方先加后判）。
pub(super) fn rr3_discard_due(total: u64, n: usize) -> bool {
    total % DISCARD_REPORT_BYTES < n as u64
}

/// 无连接时的一块：计入丢弃，首次进入与每 ~64KiB 窗口各打一行。
pub(super) fn rr3_route_discard(n: usize, dropped: &AtomicU64, discarding: &mut bool) {
    let total = dropped.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
    if !*discarding {
        *discarding = true;
        log("uds 未就绪：UART 上行开始丢弃（不缓冲，等 rrd 就绪后自愈）");
    } else if rr3_discard_due(total, n) {
        log(&format!("UART 上行丢弃累计 {total} 字节"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_gate() {
        assert!(rr3_log_gate(0) && rr3_log_gate(1) && rr3_log_gate(2));
        assert!(!rr3_log_gate(3) && !rr3_log_gate(28));
        assert!(rr3_log_gate(29), "第 30 次留一条摘要");
        assert!(!rr3_log_gate(30));
        assert!(rr3_log_gate(59), "第 60 次留一条摘要");
    }

    /// 丢弃上报窗（批681）：只在跨过 64KiB 边界的那一块报，窗口内静默；
    /// 窗口边界含"落在边界后不足一块"的一段（与旧 4KiB 判据同形）。
    #[test]
    fn discard_due_window() {
        let w = 64 * 1024u64;
        assert!(!rr3_discard_due(1024, 512), "窗口内不报");
        assert!(rr3_discard_due(w + 100, 512), "跨过边界即报");
        assert!(rr3_discard_due(3 * w + 100, 512), "每跨一个窗口报一次");
        assert!(!rr3_discard_due(2 * w + 4096, 512), "距边界还远不报");
    }

    #[test]
    fn link_sum() {
        let b = Rr3LinkBytes::default();
        b.up.fetch_add(12, Ordering::Relaxed);
        b.down.fetch_add(7, Ordering::Relaxed);
        let d = AtomicU64::new(3);
        assert_eq!(
            rr3_link_sum(&b, &d),
            "链路收口：上行 12 B / 下行 7 B / 丢弃 3 B"
        );
    }
}
