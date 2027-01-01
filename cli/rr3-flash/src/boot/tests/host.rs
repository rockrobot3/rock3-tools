// SPDX-License-Identifier: Apache-2.0
//! 主机健康门纯函数判据测试（U25）：稳定窗/面板/六模块/聚合负例逐条点名。

use super::super::host::rr3_host_check;

fn rr3_hrow(name: &str, phase: &str) -> String {
    format!("{name} 1 {phase} 100 5000 10 120 20 0 0 false")
}

fn rr3_host_log(st_phase: &str, hl_phase: &str, agg: &str) -> String {
    let st = [
        rr3_hrow("rr3-act", st_phase),
        rr3_hrow("rr3-brain", "running"),
        rr3_hrow("rr3-connect", "running"),
        rr3_hrow("rr3-interact", "running"),
        rr3_hrow("rr3-power", "running"),
        rr3_hrow("rr3-sense", "running"),
    ]
    .join("\n");
    let hl = [
        rr3_hrow("rr3-act", hl_phase),
        rr3_hrow("rr3-brain", "running"),
        rr3_hrow("rr3-connect", "running"),
        rr3_hrow("rr3-interact", "running"),
        rr3_hrow("rr3-power", "running"),
        rr3_hrow("rr3-sense", "running"),
    ]
    .join("\n");
    format!(
        "RR3_HEALTH rrd=active\nRR3_HEALTH panel=ok\nRR3_HEALTH stable=5\n{{\"ok\":true,\"module\":\"rr3-interact\",\"version\":\"0.0.8\"}}\nNAME  TASK  PHASE\n{st}\nboot = tier=host audio=null\nNAME  TASK  PHASE  HB_MS  WD_MS  SINCE_BEAT_MS  PEAK_MS  BOOT_MS  FAN_DROP  CRASH  EXHAUSTED\n{hl}\n{agg}"
    )
}

#[test]
fn host_gate_pass() {
    let mut errs = Vec::new();
    rr3_host_check(
        &rr3_host_log(
            "running",
            "running",
            "restart_exhausted=0 watchdog_overruns=0",
        ),
        &mut errs,
    );
    assert!(errs.is_empty(), "{errs:?}");
}

#[test]
fn host_gate_rej_missing_stable_and_panel() {
    let log = rr3_host_log(
        "running",
        "running",
        "restart_exhausted=0 watchdog_overruns=0",
    )
    .replace("RR3_HEALTH stable=5", "")
    .replace("\"ok\":true", "\"ok\":false");
    let mut errs = Vec::new();
    rr3_host_check(&log, &mut errs);
    assert!(errs.iter().any(|e| e.contains("稳定窗")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("healthz")), "{errs:?}");
}

#[test]
fn host_gate_rej_module_phase() {
    let log = rr3_host_log(
        "degraded",
        "running",
        "restart_exhausted=0 watchdog_overruns=0",
    );
    let mut errs = Vec::new();
    rr3_host_check(&log, &mut errs);
    assert!(
        errs.iter()
            .any(|e| e.contains("ctl.status") && e.contains("rr3-act=degraded")),
        "{errs:?}"
    );

    let log2 = rr3_host_log(
        "running",
        "failed",
        "restart_exhausted=0 watchdog_overruns=0",
    );
    let mut errs2 = Vec::new();
    rr3_host_check(&log2, &mut errs2);
    assert!(
        errs2
            .iter()
            .any(|e| e.contains("ctl.health") && e.contains("rr3-act=failed")),
        "{errs2:?}"
    );
}

#[test]
fn host_gate_rej_aggregate() {
    let log = rr3_host_log(
        "running",
        "running",
        "restart_exhausted=1 watchdog_overruns=2",
    );
    let mut errs = Vec::new();
    rr3_host_check(&log, &mut errs);
    assert!(errs.iter().any(|e| e.contains("聚合异常")), "{errs:?}");
}
