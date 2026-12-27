// SPDX-License-Identifier: Apache-2.0
//! 可选开关缺值拒绝测试：缺值不得静默当作未指定。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const STATION: &str = r#"schema = "rock3.station.v1"
station = "ft-01"
sku = "pi4b-solo"
channel = "factory"
allowed_actions = ["test"]
test_limits_profile = "pi4b-full"
network_policy = "lan"
role = "test"
"#;

fn rr3_args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// 整读上限（S49-458）：超大文件须拒且不整读入内存，小文件照常读出。
#[test]
fn read_text_over_cap_rej() {
    use std::io::Write;
    let dir = rr3_tmp("bigread");
    let p = dir.join("huge.jsonl");
    let f = std::fs::File::create(&p).unwrap();
    f.set_len(64 * 1024 * 1024 + 1).unwrap();
    let s = p.to_string_lossy().into_owned();
    let e = crate::args::rr3_read_text(&s).unwrap_err();
    assert!(e.to_string().contains("上限"), "{e}");
    let mut small = std::fs::File::create(&p).unwrap();
    small.write_all(b"abc").unwrap();
    assert_eq!(crate::args::rr3_read_text(&s).unwrap(), "abc");
}

#[test]
fn opt_missing_scan_audit() {
    let dir = rr3_tmp("optscan");
    let cfg = dir.join("station.toml");
    let ledger = dir.join("scans.jsonl");
    std::fs::write(&cfg, STATION).unwrap();
    let cfg_s = cfg.to_string_lossy().into_owned();
    let led_s = ledger.to_string_lossy().into_owned();
    let argv = rr3_args(&[
        "scan", "--config", &cfg_s, "--sn", "RK3A0001", "--action", "test", "--ledger", &led_s,
        "--audit",
    ]);
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --audit 取值"), "{}", e.msg);
    assert!(!ledger.exists(), "缺值不得静默跳过审计后落盘");
    let bad_actor = rr3_args(&[
        "scan", "--config", &cfg_s, "--sn", "RK3A0001", "--action", "test", "--ledger", &led_s,
        "--actor", "--json",
    ]);
    let e = rr3_dispatch(&bad_actor).unwrap_err();
    assert!(e.msg.contains("缺少 --actor 取值"), "{}", e.msg);
}

#[test]
fn opt_missing_cohort_selector() {
    let dir = rr3_tmp("optcoh");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    std::fs::write(&fleet, "{}").unwrap();
    let fleet_s = fleet.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let argv = rr3_args(&[
        "cohort", "select", "--fleet", &fleet_s, "--out", &out_s, "--limit", "1", "--batch",
    ]);
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --batch 取值"), "{}", e.msg);
}

#[test]
fn opt_missing_stats_target() {
    let dir = rr3_tmp("optstats");
    let ledger = dir.join("scan.jsonl");
    std::fs::write(&ledger, "").unwrap();
    let led_s = ledger.to_string_lossy().into_owned();
    let argv = rr3_args(&["stats", "--ledger", &led_s, "--target-per-hour", "--json"]);
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --target-per-hour 取值"), "{}", e.msg);
}

#[test]
fn opt_missing_unit_status() {
    let dir = rr3_tmp("optunit");
    let rec = dir.join("unit.json");
    let ledger = dir.join("unit.jsonl");
    let doc = serde_json::json!({
        "schema": "rock3.unit-record.v1",
        "sn": "RK3A0009", "sku": "pi4b-solo", "hw_rev": "revA", "batch": "B2612",
        "work_order": "WO-001", "channel": "factory", "status": "active",
        "firmware_version": "0.0.8",
        "manifest_digest": format!("sha256:{}", "ab".repeat(32)),
        "provisioning_ref": format!("sha256:{}", "cd".repeat(32)),
        "created_unix": 1798000000u64, "updated_unix": 1798000400u64,
        "events": [{"ts": 1798000000u64, "kind": "provisioned", "station": "st-01", "result": "pass"}],
    })
    .to_string();
    std::fs::write(&rec, doc).unwrap();
    let rec_s = rec.to_string_lossy().into_owned();
    let led_s = ledger.to_string_lossy().into_owned();
    let add = rr3_args(&["unit", "add", "--records", &led_s, "--file", &rec_s]);
    rr3_dispatch(&add).unwrap();
    let before = std::fs::read_to_string(&ledger).unwrap();
    let ev = rr3_args(&[
        "unit",
        "event",
        "--records",
        &led_s,
        "--sn",
        "RK3A0009",
        "--kind",
        "tested",
        "--station",
        "st-01",
        "--result",
        "pass",
        "--status",
    ]);
    let e = rr3_dispatch(&ev).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --status 取值"), "{}", e.msg);
    assert_eq!(std::fs::read_to_string(&ledger).unwrap(), before);
    let ev_bad = rr3_args(&[
        "unit",
        "event",
        "--records",
        &led_s,
        "--sn",
        "RK3A0009",
        "--kind",
        "tested",
        "--station",
        "st-01",
        "--result",
        "pass",
        "--note",
        "--json",
    ]);
    let e = rr3_dispatch(&ev_bad).unwrap_err();
    assert!(e.msg.contains("缺少 --note 取值"), "{}", e.msg);
}

#[test]
fn opt_missing_batch_note_and_filter() {
    let dir = rr3_tmp("optbatch");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let st_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &st_s,
    ]))
    .unwrap();
    rr3_dispatch(&rr3_args(&["batch", "next", "--state", &st_s])).unwrap();
    let before = std::fs::read_to_string(&state).unwrap();
    let fin = rr3_args(&[
        "batch", "finish", "--state", &st_s, "--sn", "RK3A0001", "--status", "passed", "--note",
    ]);
    let e = rr3_dispatch(&fin).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --note 取值"), "{}", e.msg);
    assert_eq!(std::fs::read_to_string(&state).unwrap(), before);
    let list = rr3_args(&["batch", "list", "--state", &st_s, "--status"]);
    let e = rr3_dispatch(&list).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --status 取值"), "{}", e.msg);
}

/// 未知开关即拒：`--limti 5` 这类拼错带值也不得被静默忽略（否则全量导出）。
#[test]
fn opt_unknown_flag_rejected() {
    let dir = rr3_tmp("optunknown");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    std::fs::write(&fleet, "{}").unwrap();
    let fleet_s = fleet.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let argv = rr3_args(&[
        "cohort", "select", "--fleet", &fleet_s, "--out", &out_s, "--limti", "5",
    ]);
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("未知开关 --limti"), "{}", e.msg);
    assert!(!out.exists(), "未知开关拒前不得落盘");
}

/// 重复开关即拒：`--sn A --sn B` 只取首值会静默忽略后者，须在入口 fail-closed。
#[test]
fn opt_dup_flag_rejected() {
    let dir = rr3_tmp("optdup");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    std::fs::write(&fleet, "{}").unwrap();
    let fleet_s = fleet.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let argv = rr3_args(&[
        "cohort", "select", "--fleet", &fleet_s, "--fleet", &fleet_s, "--out", &out_s,
    ]);
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("开关重复 --fleet"), "{}", e.msg);
    assert!(!out.exists(), "重复开关拒前不得落盘");
}

#[test]
fn opt_missing_label_and_audit() {
    let dir = rr3_tmp("optlab");
    let recs = dir.join("unit.jsonl");
    let out = dir.join("labels.json");
    std::fs::write(&recs, "").unwrap();
    let recs_s = recs.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let lab = rr3_args(&[
        "label",
        "export",
        "--records",
        &recs_s,
        "--out",
        &out_s,
        "--date",
    ]);
    let e = rr3_dispatch(&lab).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --date 取值"), "{}", e.msg);
    let ledger = dir.join("audit.jsonl");
    let led_s = ledger.to_string_lossy().into_owned();
    let add = rr3_args(&[
        "audit", "add", "--ledger", &led_s, "--actor", "op-07", "--role", "test", "--action",
        "scan", "--target", "RK3A0001", "--result", "allow", "--reason",
    ]);
    let e = rr3_dispatch(&add).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("缺少 --reason 取值"), "{}", e.msg);
    assert!(!ledger.exists());
}

/// 位置参数形制门（S49-208）：命令/子命令位之外的裸词一律拒，不得静默忽略。
#[test]
fn stray_positional_rej() {
    let e = rr3_dispatch(&rr3_args(&["scan", "bogus", "--config", "/tmp/x"])).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("多余位置参数 bogus"), "{}", e.msg);
    let e = rr3_dispatch(&rr3_args(&["scan", "--config", "/tmp/x", "stray"])).unwrap_err();
    assert!(e.msg.contains("多余位置参数 stray"), "{}", e.msg);
    let e = rr3_dispatch(&rr3_args(&["station", "check", "extra"])).unwrap_err();
    assert!(e.msg.contains("多余位置参数 extra"), "{}", e.msg);
    let e = rr3_dispatch(&rr3_args(&["stats", "now"])).unwrap_err();
    assert!(e.msg.contains("多余位置参数 now"), "{}", e.msg);
    let e = rr3_dispatch(&rr3_args(&["--json", "station"])).unwrap_err();
    assert_eq!(e.code, "usage");
}
