// SPDX-License-Identifier: Apache-2.0
//! 稳态段 status 读数解析（自 steady.rs 按职责拆出，守 400 行管理档）。

use super::Rr3SteadyAgg;
use crate::chain::RR3_CHAIN_OBS;

/// 收尾一次 `rr3-ctl status`：取三个**单调**计数与落盘峰值。
/// 缺行即点名——静默当 0 会把"没采到"伪装成"很健康"。
impl Rr3SteadyAgg {
    pub(crate) fn rr3_steady_tail(&mut self, status: &str) -> Result<(), String> {
        let tail = rr3_steady_scan(status)?;
        self.fan_dropped = Some(tail.fan_dropped);
        self.fan_wr_timeout = Some(tail.fan_wr_timeout);
        self.log_slow = Some(tail.log_slow);
        self.log_max_us = tail.log_max_us;
        self.beat_rejected = tail.beat_rejected;
        Ok(())
    }
}

/// 收尾 status 的读数（机制面，批768 从元组收成结构体）：三项受判计数是必选项，
/// 落盘峰值与拒心跳读数可缺（缺 = 报告渲染 `?`，不冒充 0）。
#[derive(Debug, Default)]
struct Rr3SteadyTail {
    fan_dropped: u64,
    fan_wr_timeout: u64,
    log_slow: u64,
    log_max_us: Option<u64>,
    beat_rejected: Option<u64>,
}

/// 扫 status 文本取读数（缺行点名；`beat_rejected` 可缺，只入报告）。
fn rr3_steady_scan(status: &str) -> Result<Rr3SteadyTail, String> {
    let mut fd = None;
    let mut wr = None;
    let mut slow = None;
    let mut max_us = None;
    let mut br = None;
    for line in status.lines() {
        rr3_steady_line(
            line.trim(),
            &mut fd,
            &mut wr,
            &mut slow,
            &mut max_us,
            &mut br,
        )?;
    }
    let Some(fan_dropped) = fd else {
        return Err("status 缺 fan_dropped 行".into());
    };
    let Some(fan_wr_timeout) = wr else {
        return Err("status 缺 fan_write_timeout 行".into());
    };
    let Some(log_slow) = slow else {
        return Err("status 缺 log_write 行".into());
    };
    Ok(Rr3SteadyTail {
        fan_dropped,
        fan_wr_timeout,
        log_slow,
        log_max_us: max_us,
        beat_rejected: br,
    })
}

/// 扫一行 status：先试计数行，再试落盘行；其余行忽略。
fn rr3_steady_line(
    line: &str,
    fd: &mut Option<u64>,
    wr: &mut Option<u64>,
    slow: &mut Option<u64>,
    max_us: &mut Option<u64>,
    br: &mut Option<u64>,
) -> Result<(), String> {
    if rr3_steady_counter(line, fd, wr, br)? {
        return Ok(());
    }
    let Some((max, s)) = rr3_steady_log_line(line)? else {
        return Ok(());
    };
    *max_us = Some(max);
    *slow = Some(s);
    Ok(())
}

/// 全局计数行（`fan_dropped` / `fan_write_timeout` / `beat_rejected`）：
/// 命中即写槽并返回 true（每行至多属一个槽）。
fn rr3_steady_counter(
    line: &str,
    fd: &mut Option<u64>,
    wr: &mut Option<u64>,
    br: &mut Option<u64>,
) -> Result<bool, String> {
    let table = [
        ("fan_dropped = ", &mut *fd, "fan_dropped"),
        ("fan_write_timeout = ", &mut *wr, "fan_write_timeout"),
        ("beat_rejected = ", &mut *br, "beat_rejected"),
    ];
    for (prefix, slot, name) in table {
        if let Some(v) = line.strip_prefix(prefix) {
            *slot = Some(rr3_steady_num(v, line, name)?);
            return Ok(true);
        }
    }
    Ok(false)
}

/// `log_write = max_us=N slow=M` 一行；不是该行回 None。
fn rr3_steady_log_line(line: &str) -> Result<Option<(u64, u64)>, String> {
    let Some(v) = line.strip_prefix("log_write = max_us=") else {
        return Ok(None);
    };
    let Some((max, slow)) = v.split_once(" slow=") else {
        return Err(format!("log_write 行缺 slow（{line}）"));
    };
    Ok(Some((
        rr3_steady_num(max, line, "log_sink_max_us")?,
        rr3_steady_num(slow, line, "log_sink_slow")?,
    )))
}

/// 一行 health 的解析结果（表头/观察者返回 None）。
pub(super) struct Rr3SteadyRow {
    pub(super) name: String,
    pub(super) phase: String,
    pub(super) heartbeat_ms: u64,
    pub(super) watchdog_ms: u64,
    pub(super) since_ms: u64,
    pub(super) peak_ms: u64,
    pub(super) boot_ms: Option<u64>,
    pub(super) fan_dropped: u64,
}

/// 非模块行：表头、空行与运行级汇总（`restart_exhausted=… watchdog_overruns=…`）。
fn rr3_steady_skip(line: &str) -> bool {
    line.starts_with("NAME") || line.starts_with("restart_exhausted=") || line.trim().is_empty()
}

/// 解析一行 health；`beat_peak_ms` 列缺位按 0（旧格式兼容，不静默当健康）。
pub(super) fn rr3_steady_row(line: &str) -> Result<Option<Rr3SteadyRow>, String> {
    if rr3_steady_skip(line) {
        return Ok(None);
    }
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 6 {
        return Err(format!("health 行字段不足（{line}）"));
    }
    if f[0] == RR3_CHAIN_OBS {
        return Ok(None);
    }
    Ok(Some(rr3_steady_row_of(&f, line)?))
}

/// 已拆好的 health 列 → 行结构：必填列数字校验，可选列缺位按 0/None（旧格式兼容）。
fn rr3_steady_row_of(f: &[&str], line: &str) -> Result<Rr3SteadyRow, String> {
    let peak_ms = rr3_steady_opt_num(f, 6, line, "beat_peak_ms")?.unwrap_or(0);
    let boot_ms = rr3_steady_opt_num(f, 7, line, "boot_ms")?;
    // FAN_DROP 列缺位按 0（旧格式兼容；数值错仍报错）
    let fan_dropped = rr3_steady_opt_num(f, 8, line, "fan_dropped")?.unwrap_or(0);
    Ok(Rr3SteadyRow {
        name: f[0].to_string(),
        phase: f[2].to_string(),
        heartbeat_ms: rr3_steady_num(f[3], line, "heartbeat_ms")?,
        watchdog_ms: rr3_steady_num(f[4], line, "watchdog_ms")?,
        since_ms: rr3_steady_num(f[5], line, "since_beat_ms")?,
        peak_ms,
        boot_ms,
        fan_dropped,
    })
}

/// 可缺列（`?` = 未定格）的解析：缺列与 `?` 都回 None，其余必须是数字。
fn rr3_steady_opt_num(
    f: &[&str],
    at: usize,
    line: &str,
    field: &str,
) -> Result<Option<u64>, String> {
    let Some(&v) = f.get(at).filter(|v| **v != "?") else {
        return Ok(None);
    };
    Ok(Some(rr3_steady_num(v, line, field)?))
}

/// 六列里的数字列：非数字即点名（`?` 占位不许静默当 0）。
fn rr3_steady_num(s: &str, line: &str, field: &str) -> Result<u64, String> {
    s.parse()
        .map_err(|_| format!("health 行 {field} 非数字（{line}）"))
}
