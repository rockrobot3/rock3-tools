// SPDX-License-Identifier: Apache-2.0
//! 返修记录校验测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const RMA_VALID: &str = r#"{
  "schema": "rock3.rma.v1",
  "rma_id": "RMA-2026-0001",
  "sn": "RK3A0001",
  "reason": "periph_fault",
  "status": "replaced",
  "received_unix": 1798001000,
  "updated_unix": 1798001800,
  "fault_codes": ["I2C_TIMEOUT"],
  "swap": {"old_sn": "RK3A0001", "new_sn": "RK3A0101"},
  "history": [
    {"ts": 1798001000, "action": "received", "operator": "op-01", "result": "info"},
    {"ts": 1798001800, "action": "swapped", "operator": "op-02", "result": "pass"}
  ]
}"#;

#[test]
fn rma_check_ok() {
    let dir = rr3_tmp("rmaok");
    let file = dir.join("rma.json");
    std::fs::write(&file, RMA_VALID).unwrap();
    let argv: Vec<String> = vec![
        "rma".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["rma_id"], "RMA-2026-0001");
    assert_eq!(v["record"]["swap"]["new_sn"], "RK3A0101");
    assert_eq!(v["record"]["history"].as_array().unwrap().len(), 2);
}

#[test]
fn rma_check_bad() {
    let dir = rr3_tmp("rmabad");
    let file = dir.join("rma.json");
    let bad = RMA_VALID.replace("RK3A0101", "RK3A0001");
    std::fs::write(&file, bad).unwrap();
    let argv: Vec<String> = vec![
        "rma".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
}
