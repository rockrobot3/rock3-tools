// SPDX-License-Identifier: Apache-2.0
//! 默认演练的判据面：rr3-ctl 巡检（status/状态表/health/logs/ota）与 sim 源不变量。
//!
//! 只读判据，不编排进程：取数经 `assemble` 的 rr3-ctl 出口，失败文案点名日志与
//! 期望值；编排（夹具/起进程/收尾）留在 `run.rs`，本层可单独审「演练到底判了什么」。

use std::path::Path;

use crate::assemble::{rr3_ctl_maybe_fail, rr3_ctl_out, rr3_ctl_status_rows as rr3_ctl_rows};
use crate::drill::{rr3_section, RR3_DRILL_PUBLISHER, RR3_DRILL_RESIDENT, RR3_SIM_B_TOPIC};

/// 5. rr3-ctl 四命令巡检：status 断言 → 状态表断言 → health/logs/ota 报告。
pub(super) fn rr3_ctl_audit(
    rrctl: &Path,
    socket: &Path,
    log_path: &Path,
    report: &mut String,
) -> Result<(), String> {
    rr3_audit_status(rrctl, socket, log_path, report)?;
    let rows = rr3_ctl_rows(rrctl, socket);
    rr3_rows_audit(&rows, report)?;
    rr3_ctl_reports(rrctl, socket, report)?;
    Ok(())
}

/// status 巡检：输出入报告 + denied_publish 归零门。
fn rr3_audit_status(
    rrctl: &Path,
    socket: &Path,
    log_path: &Path,
    report: &mut String,
) -> Result<(), String> {
    report.push_str(rr3_section("rr3-ctl status 巡检").as_str());
    let status_out = rr3_ctl_out(rrctl, socket, "status")?;
    report.push_str(&status_out);
    // denied_publish = 0 是"事件真被接受"的线上证据：发布被拒会在这里现形
    rr3_denied_gate(&status_out, log_path)
}

/// denied_publish = 0 是"事件真被接受"的线上证据（发布被拒即红）。
fn rr3_denied_gate(status_out: &str, log_path: &Path) -> Result<(), String> {
    if !status_out.contains("denied_publish = 0") {
        return Err(format!(
            "denied_publish ≠ 0：{RR3_SIM_B_TOPIC} 的发布被 rrd 拒了，见日志 {log_path:?}\n{status_out}"
        ));
    }
    Ok(())
}

/// 状态表断言：resident 必须仍在 running；发布者若出现，终相不许是 running。
/// 发布者退场后的终相**不作死断言**：sim_peer 的 publish_once 退场不排空接收
/// 队列，未读广播帧会让对端把 FIN 变 RST（sim_peer.rs 的 abort 支注释记了同一
/// 形状），终相随收尾路径在 unregistered/failed 两可——只断言"不在 running 了"。
fn rr3_rows_audit(rows: &[(String, u64, String)], report: &mut String) -> Result<(), String> {
    rr3_resident_running(rows)?;
    rr3_publisher_audit(rows, report)
}

/// resident 必须仍在 running（巡检期间掉线即红）。
fn rr3_resident_running(rows: &[(String, u64, String)]) -> Result<(), String> {
    if !rows
        .iter()
        .any(|(n, _, p)| n == RR3_DRILL_RESIDENT && p == "running")
    {
        return Err(format!(
            "{RR3_DRILL_RESIDENT} 不在 running（巡检期间掉线？）：{rows:?}"
        ));
    }
    Ok(())
}

/// 发布者若出现，终相不许是 running；退场后两可，只登记注记。
fn rr3_publisher_audit(rows: &[(String, u64, String)], report: &mut String) -> Result<(), String> {
    let Some((n, _, p)) = rows.iter().find(|(n, _, _)| n == RR3_DRILL_PUBLISHER) else {
        return Ok(());
    };
    if p == "running" {
        return Err(format!("{n} 退场后仍 running（EOF 没被记账？）：{rows:?}"));
    }
    report.push_str(&format!(
        "注：{n} 终相 = {p}（退场未排空 → 终相两可，见 sim_peer.rs）\n"
    ));
    Ok(())
}

/// health/logs 原样入报告（取不到即整体报错）；ota 空参被 CLI 拒，非 0 退出才是预期。
fn rr3_ctl_reports(rrctl: &Path, socket: &Path, report: &mut String) -> Result<(), String> {
    report.push_str(rr3_section("rr3-ctl health").as_str());
    report.push_str(&rr3_ctl_out(rrctl, socket, "health")?);
    report.push_str(rr3_section("rr3-ctl logs（rrd 日志环尾部）").as_str());
    report.push_str(&rr3_ctl_out(rrctl, socket, "logs")?);
    report.push_str(rr3_section("rr3-ctl ota（空参预期非 0：CLI 参数面即拒）").as_str());
    rr3_ota_report(rrctl, socket, report);
    Ok(())
}

/// ota 空参预期非 0：成功反而是意外，两种形态都写进报告。
fn rr3_ota_report(rrctl: &Path, socket: &Path, report: &mut String) {
    let text = rr3_ctl_maybe_fail(rrctl, socket, "ota").map_or_else(
        |(code, out)| format!("按预期被拒（exit {code}）:\n{out}"),
        |out| format!("意外成功：\n{out}"),
    );
    report.push_str(&text);
}

/// 6. sim 设备源不变量（rr-hal 同一种流）。
pub(super) fn rr3_prove_stream(report: &mut String) {
    let stream = crate::devices::rr3_sim_silence(1600);
    report.push_str(rr3_section("sim 设备源不变量").as_str());
    report.push_str(&format!(
        "backend=sim，1600 帧 @16kHz → {}ms（与 linux 后端同一种流）\n",
        stream.rr3_pcm_duration_ms()
    ));
}
