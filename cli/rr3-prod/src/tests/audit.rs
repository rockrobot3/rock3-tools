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
    let bad_allow: Vec<String> = vec![
        "audit".into(),
        "add".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--actor".into(),
        "op-02".into(),
        "--role".into(),
        "test".into(),
        "--action".into(),
        "flash".into(),
        "--target".into(),
        "RK3A0001".into(),
        "--result".into(),
        "allow".into(),
    ];
    assert_eq!(
        rr3_dispatch(&bad_allow).unwrap_err().code,
        "usage",
        "越权 allow 不得登记（否则台账自身无法通过 verify）"
    );
    assert_eq!(
        std::fs::read_to_string(&ledger).unwrap().lines().count(),
        1,
        "拒收不得追加行"
    );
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
    let label: Vec<String> = vec![
        "audit".into(),
        "permit".into(),
        "--role".into(),
        "pack".into(),
        "--action".into(),
        "label".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&label).unwrap()).unwrap();
    assert_eq!(v["allowed"], true);
    let flash_label: Vec<String> = vec![
        "audit".into(),
        "permit".into(),
        "--role".into(),
        "flash".into(),
        "--action".into(),
        "label".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&flash_label).unwrap()).unwrap();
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

#[test]
fn audit_verify_ok() {
    let dir = rr3_tmp("audver");
    let ledger = dir.join("audit.jsonl");
    let led_s = ledger.to_string_lossy().into_owned();
    let add = |role: &str, action: &str, result: &str| -> Vec<String> {
        vec![
            "audit".into(),
            "add".into(),
            "--ledger".into(),
            led_s.clone(),
            "--actor".into(),
            "op-03".into(),
            "--role".into(),
            role.into(),
            "--action".into(),
            action.into(),
            "--target".into(),
            "RK3A0001".into(),
            "--result".into(),
            result.into(),
        ]
    };
    rr3_dispatch(&add("test", "scan", "allow")).unwrap();
    rr3_dispatch(&add("test", "flash", "deny")).unwrap();
    let verify = vec![
        "audit".into(),
        "verify".into(),
        "--ledger".into(),
        led_s.clone(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&verify).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["total"], 2);
    assert_eq!(v["allow"], 1);
    assert_eq!(v["deny"], 1);
    let tampered = dir.join("tampered.jsonl");
    let line = serde_json::json!({
        "schema": "rock3.audit.v1", "ts": 1798003000, "actor": "op-03",
        "role": "test", "action": "flash", "target": "RK3A0001", "result": "allow",
    });
    std::fs::write(&tampered, format!("{line}\n")).unwrap();
    let bad = vec![
        "audit".into(),
        "verify".into(),
        "--ledger".into(),
        tampered.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
    let empty = dir.join("empty.jsonl");
    std::fs::write(&empty, "").unwrap();
    let bad = vec![
        "audit".into(),
        "verify".into(),
        "--ledger".into(),
        empty.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
    let corrupt = dir.join("corrupt.jsonl");
    let ok_line = std::fs::read_to_string(&ledger)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_string();
    std::fs::write(&corrupt, format!("{ok_line}\n{{bad\n")).unwrap();
    let bad = vec![
        "audit".into(),
        "verify".into(),
        "--ledger".into(),
        corrupt.to_string_lossy().into_owned(),
    ];
    let err = rr3_dispatch(&bad).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 2 行"));
    let missing = dir.join("no-such.jsonl");
    let bad = vec![
        "audit".into(),
        "verify".into(),
        "--ledger".into(),
        missing.to_string_lossy().into_owned(),
    ];
    let err = rr3_dispatch(&bad).unwrap_err();
    assert_eq!(err.code, "io");
    assert!(
        err.msg.contains("读取审计台账失败") && err.msg.contains("no-such.jsonl"),
        "读错须带路径与原因: {}",
        err.msg
    );
}
