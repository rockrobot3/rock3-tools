// SPDX-License-Identifier: Apache-2.0
//! 工位配置校验与扫码缓存测试。

use crate::args::rr3_dispatch;
use crate::scan::rr3_scan_append;
use crate::station::{rr3_station_parse, Station};

const STATION_TOML: &str = r#"schema = "rock3.station.v1"
station = "ft-01"
sku = "pi4b-solo"
channel = "factory"
allowed_actions = ["test", "label"]
test_limits_profile = "pi4b-full"
network_policy = "lan"
role = "test"
"#;

fn rr3_tmp(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rr3-prod-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rr3_station() -> Station {
    rr3_station_parse(STATION_TOML).unwrap()
}

#[test]
fn station_parse_ok() {
    let st = rr3_station();
    assert_eq!(st.id, "ft-01");
    assert_eq!(st.sku, "pi4b-solo");
    assert_eq!(st.actions, vec!["test", "label"]);
    assert_eq!(st.net, "lan");
    assert_eq!(st.role, "test");
}

#[test]
fn station_bad_key() {
    let bad = format!("{STATION_TOML}token = \"secret\"\n");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_sku() {
    let bad = STATION_TOML.replace("pi4b-solo", "unknown-sku");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_no_actions() {
    let bad = STATION_TOML.replace("[\"test\", \"label\"]", "[]");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_net() {
    let bad = STATION_TOML.replace("\"lan\"", "\"wan\"");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_role() {
    let bad = STATION_TOML.replace("\"test\"\n", "\"admin\"\n");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_id() {
    let bad = STATION_TOML.replace("ft-01", "FT_01");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn scan_appends_line() {
    let dir = rr3_tmp("scan");
    let ledger = dir.join("ledger/scans.jsonl");
    let st = rr3_station();
    let line = rr3_scan_append(&st, "RK3A0001", "test", ledger.to_str().unwrap()).unwrap();
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["sn"], "RK3A0001");
    assert_eq!(v["station"], "ft-01");
    assert_eq!(v["result"], "accepted");
    let text = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.ends_with('\n'));
}

#[test]
fn scan_bad_sn() {
    let dir = rr3_tmp("sn");
    let ledger = dir.join("s.jsonl");
    let st = rr3_station();
    assert_eq!(
        rr3_scan_append(&st, "rk3a0001", "test", ledger.to_str().unwrap())
            .unwrap_err()
            .code,
        "usage"
    );
    assert!(!ledger.exists());
}

#[test]
fn scan_bad_action() {
    let dir = rr3_tmp("act");
    let ledger = dir.join("s.jsonl");
    let st = rr3_station();
    assert_eq!(
        rr3_scan_append(&st, "RK3A0001", "flash", ledger.to_str().unwrap())
            .unwrap_err()
            .code,
        "usage"
    );
    assert!(!ledger.exists());
}

#[test]
fn dispatch_station() {
    let dir = rr3_tmp("dstat");
    let cfg = dir.join("station.toml");
    std::fs::write(&cfg, STATION_TOML).unwrap();
    let argv: Vec<String> = vec![
        "station".into(),
        "check".into(),
        "--config".into(),
        cfg.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    assert!(out.contains("\"command\":\"station\""));
}

#[test]
fn dispatch_scan() {
    let dir = rr3_tmp("dscan");
    let cfg = dir.join("station.toml");
    let ledger = dir.join("scans.jsonl");
    std::fs::write(&cfg, STATION_TOML).unwrap();
    let argv: Vec<String> = vec![
        "scan".into(),
        "--config".into(),
        cfg.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0002".into(),
        "--action".into(),
        "test".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    assert!(out.contains("扫码 PASS"));
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
}

#[test]
fn dispatch_unknown() {
    let argv: Vec<String> = vec!["nope".into()];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
}

fn rr3_unit_json(sn: &str, sku: &str, status: &str) -> String {
    serde_json::json!({
        "schema": "rock3.unit-record.v1",
        "sn": sn, "sku": sku, "hw_rev": "revA", "batch": "B2612",
        "work_order": "WO-001", "channel": "factory", "status": status,
        "firmware_version": "0.0.8",
        "manifest_digest": format!("sha256:{}", "ab".repeat(32)),
        "provisioning_ref": format!("sha256:{}", "cd".repeat(32)),
        "created_unix": 1798000000u64, "updated_unix": 1798000400u64,
        "events": [{"ts": 1798000000u64, "kind": "provisioned", "station": "st-01", "result": "pass"}],
    })
    .to_string()
}

fn rr3_fleet_args(records: &std::path::Path, out: &std::path::Path) -> Vec<String> {
    vec![
        "fleet".into(),
        "export".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
    ]
}

#[test]
fn fleet_export_ok() {
    let dir = rr3_tmp("fleet");
    let recs = dir.join("records.jsonl");
    let out = dir.join("fleet.json");
    let body = format!(
        "{}\n{}\n",
        rr3_unit_json("RK3A0002", "pi4b-solo", "rework"),
        rr3_unit_json("RK3A0001", "pi4b-solo", "active")
    );
    std::fs::write(&recs, body).unwrap();
    let text = rr3_dispatch(&rr3_fleet_args(&recs, &out)).unwrap();
    assert!(text.contains("车队清单 PASS"));
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(v["schema"], "rock3.fleet.v1");
    let entries = v["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["sn"], "RK3A0001");
    assert_eq!(entries[1]["sn"], "RK3A0002");
    assert_eq!(entries[0]["last_seen_unix"], 1798000400);
}

#[test]
fn fleet_dup_sn() {
    let dir = rr3_tmp("fdup");
    let recs = dir.join("records.jsonl");
    let out = dir.join("fleet.json");
    let one = rr3_unit_json("RK3A0001", "pi4b-solo", "active");
    std::fs::write(&recs, format!("{one}\n{one}\n")).unwrap();
    let e = rr3_dispatch(&rr3_fleet_args(&recs, &out)).unwrap_err();
    assert_eq!(e.code, "config");
    assert!(!out.exists());
}

#[test]
fn fleet_bad_rec() {
    let dir = rr3_tmp("fbad");
    let recs = dir.join("records.jsonl");
    let out = dir.join("fleet.json");
    let bad = rr3_unit_json("RK3A0001", "unknown-sku", "active");
    std::fs::write(&recs, format!("{bad}\n")).unwrap();
    let e = rr3_dispatch(&rr3_fleet_args(&recs, &out)).unwrap_err();
    assert_eq!(e.code, "config");
    assert!(!out.exists());
}

#[test]
fn fleet_empty() {
    let dir = rr3_tmp("fempty");
    let recs = dir.join("records.jsonl");
    let out = dir.join("fleet.json");
    std::fs::write(&recs, "\n\n").unwrap();
    let e = rr3_dispatch(&rr3_fleet_args(&recs, &out)).unwrap_err();
    assert_eq!(e.code, "config");
}

fn rr3_fleet_doc(entries: serde_json::Value) -> String {
    serde_json::json!({
        "schema": "rock3.fleet.v1", "generated_unix": 1798001000u64, "entries": entries,
    })
    .to_string()
}

fn rr3_fleet_entry(sn: &str, batch: &str, sku: &str) -> serde_json::Value {
    serde_json::json!({
        "sn": sn, "sku": sku, "hw_rev": "revA", "firmware_version": "0.0.8",
        "channel": "stable", "status": "active", "last_seen_unix": 1798000900u64,
        "batch": batch, "work_order": "WO-001",
    })
}

#[test]
fn cohort_select_ok() {
    let dir = rr3_tmp("cohort");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    let entries = serde_json::json!([
        rr3_fleet_entry("RK3A0002", "B1", "pi4b-solo"),
        rr3_fleet_entry("RK3A0001", "B1", "pi4b-solo"),
        rr3_fleet_entry("RK3A0003", "B2", "pi4b-solo"),
    ]);
    std::fs::write(&fleet, rr3_fleet_doc(entries)).unwrap();
    let argv: Vec<String> = vec![
        "cohort".into(),
        "select".into(),
        "--fleet".into(),
        fleet.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--batch".into(),
        "B1".into(),
        "--limit".into(),
        "1".into(),
    ];
    let text = rr3_dispatch(&argv).unwrap();
    assert!(text.contains("cohort PASS"));
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(v["schema"], "rock3.cohort.v1");
    assert_eq!(v["total"], 1);
    assert_eq!(v["selector"]["batch"], "B1");
    assert_eq!(v["selector"]["limit"], 1);
    assert_eq!(v["devices"][0]["sn"], "RK3A0001");
}

#[test]
fn cohort_no_match() {
    let dir = rr3_tmp("cmiss");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    let entries = serde_json::json!([rr3_fleet_entry("RK3A0001", "B1", "pi4b-solo")]);
    std::fs::write(&fleet, rr3_fleet_doc(entries)).unwrap();
    let argv: Vec<String> = vec![
        "cohort".into(),
        "select".into(),
        "--fleet".into(),
        fleet.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--batch".into(),
        "NOPE".into(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    assert!(!out.exists());
}

#[test]
fn cohort_no_filter() {
    let dir = rr3_tmp("cnof");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    let entries = serde_json::json!([rr3_fleet_entry("RK3A0001", "B1", "pi4b-solo")]);
    std::fs::write(&fleet, rr3_fleet_doc(entries)).unwrap();
    let argv: Vec<String> = vec![
        "cohort".into(),
        "select".into(),
        "--fleet".into(),
        fleet.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
    assert!(!out.exists());
}

#[test]
fn cohort_bad_fleet() {
    let dir = rr3_tmp("cbad");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    let entries = serde_json::json!([
        rr3_fleet_entry("RK3A0001", "B1", "pi4b-solo"),
        rr3_fleet_entry("RK3A0001", "B1", "pi4b-solo"),
    ]);
    std::fs::write(&fleet, rr3_fleet_doc(entries)).unwrap();
    let argv: Vec<String> = vec![
        "cohort".into(),
        "select".into(),
        "--fleet".into(),
        fleet.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--batch".into(),
        "B1".into(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    assert!(!out.exists());
}
