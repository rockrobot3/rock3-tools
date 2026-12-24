// SPDX-License-Identifier: Apache-2.0
//! 履历事件追加测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

fn rr3_rec() -> String {
    serde_json::json!({
        "schema": "rock3.unit-record.v1",
        "sn": "RK3A0009", "sku": "pi4b-solo", "hw_rev": "revA", "batch": "B2612",
        "work_order": "WO-001", "channel": "factory", "status": "active",
        "firmware_version": "0.0.8",
        "manifest_digest": format!("sha256:{}", "ab".repeat(32)),
        "provisioning_ref": format!("sha256:{}", "cd".repeat(32)),
        "created_unix": 1798000000u64, "updated_unix": 1798000400u64,
        "events": [{"ts": 1798000000u64, "kind": "provisioned", "station": "st-01", "result": "pass"}],
    })
    .to_string()
}

#[test]
fn unit_event_time_bounds() {
    let mut doc: serde_json::Value = serde_json::from_str(&rr3_rec()).unwrap();
    doc["events"][0]["ts"] = serde_json::json!(1798009999u64);
    let e = crate::unit::rr3_unit_parse(&doc.to_string()).unwrap_err();
    assert!(e.msg.contains("时间戳越出"), "{e:?}");
    doc["events"][0]["ts"] = serde_json::json!(100u64);
    assert!(crate::unit::rr3_unit_parse(&doc.to_string()).is_err());
}

#[test]
fn unit_event_ok() {
    let dir = rr3_tmp("uevt");
    let ledger = dir.join("records.jsonl");
    std::fs::write(&ledger, format!("{}\n", rr3_rec())).unwrap();
    let led = ledger.to_string_lossy().into_owned();
    let argv: Vec<String> = vec![
        "unit".into(),
        "event".into(),
        "--records".into(),
        led.clone(),
        "--sn".into(),
        "RK3A0009".into(),
        "--kind".into(),
        "rma".into(),
        "--station".into(),
        "st-01".into(),
        "--result".into(),
        "info".into(),
        "--code".into(),
        "RMA_OPEN".into(),
        "--note".into(),
        "返修登记".into(),
        "--status".into(),
        "rma".into(),
        "--ts".into(),
        "1798000500".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["status"], "rma");
    assert_eq!(v["record"]["updated_unix"], 1798000500u64);
    assert_eq!(v["record"]["events"].as_array().unwrap().len(), 2);
    assert_eq!(v["record"]["events"][1]["error_code"], "RMA_OPEN");
    let bad: Vec<String> = vec![
        "unit".into(),
        "event".into(),
        "--records".into(),
        led.clone(),
        "--sn".into(),
        "RK3A0009".into(),
        "--kind".into(),
        "lost".into(),
        "--station".into(),
        "st-01".into(),
        "--result".into(),
        "info".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
    let bad_ts: Vec<String> = vec![
        "unit".into(),
        "event".into(),
        "--records".into(),
        led.clone(),
        "--sn".into(),
        "RK3A0009".into(),
        "--kind".into(),
        "tested".into(),
        "--station".into(),
        "st-01".into(),
        "--result".into(),
        "pass".into(),
        "--ts".into(),
        "abc".into(),
    ];
    let err = rr3_dispatch(&bad_ts).unwrap_err();
    assert_eq!(err.code, "usage");
    assert!(err.msg.contains("--ts 非法"));
    let early: Vec<String> = vec![
        "unit".into(),
        "event".into(),
        "--records".into(),
        led.clone(),
        "--sn".into(),
        "RK3A0009".into(),
        "--kind".into(),
        "tested".into(),
        "--station".into(),
        "st-01".into(),
        "--result".into(),
        "pass".into(),
        "--ts".into(),
        "100".into(),
    ];
    assert_eq!(rr3_dispatch(&early).unwrap_err().code, "config");
    let miss: Vec<String> = vec![
        "unit".into(),
        "event".into(),
        "--records".into(),
        led,
        "--sn".into(),
        "RK3A9999".into(),
        "--kind".into(),
        "tested".into(),
        "--station".into(),
        "st-01".into(),
        "--result".into(),
        "pass".into(),
    ];
    assert_eq!(rr3_dispatch(&miss).unwrap_err().code, "config");
    let corrupt = dir.join("bad.jsonl");
    std::fs::write(&corrupt, "{not-json}\n").unwrap();
    let bad_led: Vec<String> = vec![
        "unit".into(),
        "event".into(),
        "--records".into(),
        corrupt.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0009".into(),
        "--kind".into(),
        "tested".into(),
        "--station".into(),
        "st-01".into(),
        "--result".into(),
        "pass".into(),
    ];
    let err = rr3_dispatch(&bad_led).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 1 行"));
}
