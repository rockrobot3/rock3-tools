// SPDX-License-Identifier: Apache-2.0
//! 车队清单/cohort/履历查询测试。

use super::*;

pub(super) fn rr3_unit_json(sn: &str, sku: &str, status: &str) -> String {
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
fn unit_check_ok() {
    let dir = rr3_tmp("unitcheck");
    let file = dir.join("unit.json");
    std::fs::write(&file, rr3_unit_json("RK3A0001", "pi4b-solo", "active")).unwrap();
    let argv: Vec<String> = vec![
        "unit".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0001");
    let bad = dir.join("bad.json");
    std::fs::write(&bad, rr3_unit_json("RK3A0001", "unknown-sku", "active")).unwrap();
    let argv: Vec<String> = vec![
        "unit".into(),
        "check".into(),
        "--file".into(),
        bad.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let base = rr3_unit_json("RK3A0001", "pi4b-solo", "active");
    let ev_cases = [
        base.replace("\"kind\":\"provisioned\"", "\"kind\":\"unknown\""),
        base.replace("\"result\":\"pass\"", "\"result\":\"ok\""),
        base.replace("\"station\":\"st-01\"", "\"station\":\"\""),
        base.replace(
            "\"kind\":\"provisioned\"",
            "\"kind\":\"provisioned\",\"secret\":\"x\"",
        ),
        base.replace(
            "\"result\":\"pass\"",
            "\"result\":\"pass\",\"error_code\":\"bad code\"",
        ),
    ];
    for bad_json in ev_cases {
        std::fs::write(&bad, bad_json).unwrap();
        assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    }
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
fn cohort_bad_sel() {
    let dir = rr3_tmp("cbadsel");
    let fleet = dir.join("fleet.json");
    let out = dir.join("cohort.json");
    let entries = serde_json::json!([rr3_fleet_entry("RK3A0001", "B1", "pi4b-solo")]);
    std::fs::write(&fleet, rr3_fleet_doc(entries)).unwrap();
    let fleet_s = fleet.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    for (flag, value) in [
        ("--channel", "canary"),
        ("--sku", "unknown-sku"),
        ("--status", "lost"),
    ] {
        let argv: Vec<String> = vec![
            "cohort".into(),
            "select".into(),
            "--fleet".into(),
            fleet_s.clone(),
            "--out".into(),
            out_s.clone(),
            flag.into(),
            value.into(),
        ];
        assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
    }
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

#[test]
fn unit_add_ok() {
    let dir = rr3_tmp("uadd");
    let recs = dir.join("records.jsonl");
    let file = dir.join("unit.json");
    let body = rr3_unit_json("RK3A0003", "pi4b-solo", "active");
    std::fs::write(&file, &body).unwrap();
    let recs_s = recs.to_string_lossy().into_owned();
    let file_s = file.to_string_lossy().into_owned();
    let argv: Vec<String> = vec![
        "unit".into(),
        "add".into(),
        "--records".into(),
        recs_s.clone(),
        "--file".into(),
        file_s.clone(),
    ];
    assert!(rr3_dispatch(&argv).unwrap().contains("履历登记 PASS"));
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
    std::fs::write(&file, body.replace("rock3.unit-record.v1", "rock3.unit.v0")).unwrap();
    let bad: Vec<String> = vec![
        "unit".into(),
        "add".into(),
        "--records".into(),
        recs_s,
        "--file".into(),
        file_s,
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
}

#[test]
fn unit_lookup_ok() {
    let dir = rr3_tmp("ulook");
    let recs = dir.join("records.jsonl");
    let body = format!(
        "{}\n{}\n",
        rr3_unit_json("RK3A0001", "pi4b-solo", "active"),
        rr3_unit_json("RK3A0002", "pi4b-solo", "quarantine")
    );
    std::fs::write(&recs, body).unwrap();
    let argv: Vec<String> = vec![
        "unit".into(),
        "lookup".into(),
        "--records".into(),
        recs.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0002".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0002");
    assert_eq!(v["record"]["status"], "quarantine");
    assert_eq!(v["record"]["events"].as_array().unwrap().len(), 1);
    let dup = dir.join("dup.jsonl");
    let one = rr3_unit_json("RK3A0001", "pi4b-solo", "active");
    std::fs::write(&dup, format!("{one}\n{one}\n")).unwrap();
    let bad: Vec<String> = vec![
        "unit".into(),
        "lookup".into(),
        "--records".into(),
        dup.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0001".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
}

#[test]
fn unit_lookup_miss() {
    let dir = rr3_tmp("umiss");
    let recs = dir.join("records.jsonl");
    std::fs::write(
        &recs,
        format!("{}\n", rr3_unit_json("RK3A0001", "pi4b-solo", "active")),
    )
    .unwrap();
    let argv: Vec<String> = vec![
        "unit".into(),
        "lookup".into(),
        "--records".into(),
        recs.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A9999".into(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
}

#[test]
fn flag_value_not_swallowed() {
    let argv: Vec<String> = ["station", "check", "--config", "--json"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "usage", "{e:?}");
    assert!(e.msg.contains("缺少 --config"), "{e:?}");
}

/// 配置路径为符号链接须立即拒：不读穿到链接目标（与条目1083/1084 同口径）。
#[cfg(unix)]
#[test]
fn symlink_config_rejected() {
    let dir = rr3_tmp("linkcfg");
    let target = dir.join("real.toml");
    let link = dir.join("station.toml");
    std::fs::write(&target, "id = \"s1\"\n").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let argv: Vec<String> = vec![
        "station".into(),
        "check".into(),
        "--config".into(),
        link.to_string_lossy().into_owned(),
    ];
    let e = rr3_dispatch(&argv).expect_err("符号链接必须拒读");
    assert_eq!(e.code, "io", "{e:?}");
    assert!(e.msg.contains("不是普通文件"), "{e:?}");
    assert!(e.msg.contains("符号链接"), "{e:?}");
}
