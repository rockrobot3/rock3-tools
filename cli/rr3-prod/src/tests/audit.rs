// SPDX-License-Identifier: Apache-2.0
//! 权限审计事件校验与登记测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const EVENT_VALID: &str = r#"{
  "schema": "rock3.audit.v1",
  "ts": 1798003000,
  "actor": "op-01",
  "role": "test",
  "action": "scan",
  "target": "RK3A0001",
  "result": "allow",
  "station": "ft-01"
}"#;

#[test]
fn audit_check_ok() {
    let dir = rr3_tmp("audok");
    let file = dir.join("event.json");
    std::fs::write(&file, EVENT_VALID).unwrap();
    let argv: Vec<String> = vec![
        "audit".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["event"]["actor"], "op-01");
    assert_eq!(v["event"]["result"], "allow");
}

#[test]
fn audit_add_ok() {
    let dir = rr3_tmp("audadd");
    let ledger = dir.join("audit.jsonl");
    let argv: Vec<String> = vec![
        "audit".into(),
        "add".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--actor".into(),
        "op-02".into(),
        "--role".into(),
        "rma".into(),
        "--action".into(),
        "rma".into(),
        "--target".into(),
        "RMA-2026-0001".into(),
        "--result".into(),
        "deny".into(),
        "--reason".into(),
        "角色无权".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["event"]["result"], "deny");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
    let bad: Vec<String> = vec![
        "audit".into(),
        "add".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--actor".into(),
        "op-02".into(),
        "--role".into(),
        "admin".into(),
        "--action".into(),
        "scan".into(),
        "--target".into(),
        "RK3A0001".into(),
        "--result".into(),
        "allow".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "usage");
}

#[test]
fn audit_permit_ok() {
    let allow: Vec<String> = vec![
        "audit".into(),
        "permit".into(),
        "--role".into(),
        "test".into(),
        "--action".into(),
        "scan".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&allow).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["allowed"], true);
    let deny: Vec<String> = vec![
        "audit".into(),
        "permit".into(),
        "--role".into(),
        "test".into(),
        "--action".into(),
        "flash".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&deny).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["allowed"], false);
    let bad: Vec<String> = vec![
        "audit".into(),
        "permit".into(),
        "--role".into(),
        "admin".into(),
        "--action".into(),
        "scan".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "usage");
}
