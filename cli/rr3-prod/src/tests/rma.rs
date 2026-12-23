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

#[test]
fn rma_add_ok() {
    let dir = rr3_tmp("rmaadd");
    let records = dir.join("rma.jsonl");
    let argv: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0002".into(),
        "--sn".into(),
        "RK3A0002".into(),
        "--reason".into(),
        "no_boot".into(),
        "--operator".into(),
        "op-01".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["status"], "open");
    assert_eq!(v["record"]["history"][0]["action"], "received");
    let again = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(again.code, "usage");
    assert_eq!(
        std::fs::read_to_string(&records).unwrap().lines().count(),
        1
    );
}

#[test]
fn rma_add_bad() {
    let dir = rr3_tmp("rmabadadd");
    let records = dir.join("rma.jsonl");
    let argv: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0003".into(),
        "--sn".into(),
        "bad sn".into(),
        "--reason".into(),
        "doa".into(),
        "--operator".into(),
        "op-01".into(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
    assert!(!records.exists());
}

#[test]
fn rma_show_ok() {
    let dir = rr3_tmp("rmashow");
    let records = dir.join("rma.jsonl");
    let add: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0004".into(),
        "--sn".into(),
        "RK3A0004".into(),
        "--reason".into(),
        "calibration".into(),
        "--operator".into(),
        "op-01".into(),
    ];
    rr3_dispatch(&add).unwrap();
    let show: Vec<String> = vec![
        "rma".into(),
        "show".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0004".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&show).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0004");
    assert_eq!(v["record"]["status"], "open");
    let miss: Vec<String> = vec![
        "rma".into(),
        "show".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-9999".into(),
    ];
    assert_eq!(rr3_dispatch(&miss).unwrap_err().code, "config");
}

#[test]
fn rma_close_ok() {
    let dir = rr3_tmp("rmaclose");
    let records = dir.join("rma.jsonl");
    let add: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0005".into(),
        "--sn".into(),
        "RK3A0005".into(),
        "--reason".into(),
        "doa".into(),
        "--operator".into(),
        "op-01".into(),
    ];
    rr3_dispatch(&add).unwrap();
    let close: Vec<String> = vec![
        "rma".into(),
        "close".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0005".into(),
        "--operator".into(),
        "op-02".into(),
        "--status".into(),
        "closed".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&close).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["status"], "closed");
    assert_eq!(v["record"]["history"].as_array().unwrap().len(), 2);
    assert_eq!(v["record"]["history"][1]["action"], "closed");
    assert_eq!(rr3_dispatch(&close).unwrap_err().code, "usage");
    let bad_status: Vec<String> = vec![
        "rma".into(),
        "close".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--rma-id".into(),
        "RMA-2026-0005".into(),
        "--operator".into(),
        "op-02".into(),
        "--status".into(),
        "open".into(),
    ];
    assert_eq!(rr3_dispatch(&bad_status).unwrap_err().code, "usage");
}

#[test]
fn rma_list_ok() {
    let dir = rr3_tmp("rmalist");
    let records = dir.join("rma.jsonl");
    let rec_s = records.to_string_lossy().into_owned();
    let add: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0006".into(),
        "--sn".into(),
        "RK3A0006".into(),
        "--reason".into(),
        "no_boot".into(),
        "--operator".into(),
        "op-01".into(),
    ];
    rr3_dispatch(&add).unwrap();
    let list: Vec<String> = vec![
        "rma".into(),
        "list".into(),
        "--records".into(),
        rec_s,
        "--sn".into(),
        "RK3A0006".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&list).unwrap()).unwrap();
    assert_eq!(v["count"], 1);
    assert_eq!(v["records"][0]["rma_id"], "RMA-2026-0006");
    let miss: Vec<String> = vec![
        "rma".into(),
        "list".into(),
        "--records".into(),
        records.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A9999".into(),
    ];
    assert_eq!(rr3_dispatch(&miss).unwrap_err().code, "usage");
    let dup = dir.join("dup.jsonl");
    let line = std::fs::read_to_string(&records).unwrap();
    std::fs::write(&dup, format!("{line}{line}")).unwrap();
    let bad: Vec<String> = vec![
        "rma".into(),
        "list".into(),
        "--records".into(),
        dup.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0006".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
}

#[test]
fn rma_fault_ok() {
    let dir = rr3_tmp("rmafault");
    let records = dir.join("rma.jsonl");
    let rec_s = records.to_string_lossy().into_owned();
    let add: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0008".into(),
        "--sn".into(),
        "RK3A0011".into(),
        "--reason".into(),
        "periph_fault".into(),
        "--operator".into(),
        "op-01".into(),
    ];
    rr3_dispatch(&add).unwrap();
    let fault: Vec<String> = vec![
        "rma".into(),
        "fault".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0008".into(),
        "--code".into(),
        "AUDIO_LOOP".into(),
        "--operator".into(),
        "op-02".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&fault).unwrap()).unwrap();
    assert_eq!(v["record"]["fault_codes"][0], "AUDIO_LOOP");
    assert_eq!(v["record"]["history"][1]["action"], "diagnosed");
    assert_eq!(rr3_dispatch(&fault).unwrap_err().code, "usage");
    let lower: Vec<String> = vec![
        "rma".into(),
        "fault".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0008".into(),
        "--code".into(),
        "audio".into(),
        "--operator".into(),
        "op-02".into(),
    ];
    assert_eq!(rr3_dispatch(&lower).unwrap_err().code, "usage");
    let close: Vec<String> = vec![
        "rma".into(),
        "close".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0008".into(),
        "--operator".into(),
        "op-02".into(),
        "--status".into(),
        "closed".into(),
    ];
    rr3_dispatch(&close).unwrap();
    let late: Vec<String> = vec![
        "rma".into(),
        "fault".into(),
        "--records".into(),
        rec_s,
        "--rma-id".into(),
        "RMA-2026-0008".into(),
        "--code".into(),
        "NO_BOOT".into(),
        "--operator".into(),
        "op-02".into(),
    ];
    assert_eq!(rr3_dispatch(&late).unwrap_err().code, "usage");
}

#[test]
fn rma_swap_ok() {
    let dir = rr3_tmp("rmaswap");
    let records = dir.join("rma.jsonl");
    let rec_s = records.to_string_lossy().into_owned();
    let add: Vec<String> = vec![
        "rma".into(),
        "add".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0007".into(),
        "--sn".into(),
        "RK3A0008".into(),
        "--reason".into(),
        "periph_fault".into(),
        "--operator".into(),
        "op-01".into(),
    ];
    rr3_dispatch(&add).unwrap();
    let same: Vec<String> = vec![
        "rma".into(),
        "swap".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0007".into(),
        "--new-sn".into(),
        "rk3a0010".into(),
        "--operator".into(),
        "op-02".into(),
    ];
    assert_eq!(rr3_dispatch(&same).unwrap_err().code, "usage");
    let swap: Vec<String> = vec![
        "rma".into(),
        "swap".into(),
        "--records".into(),
        rec_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0007".into(),
        "--new-sn".into(),
        "RK3A0009".into(),
        "--operator".into(),
        "op-02".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&swap).unwrap()).unwrap();
    assert_eq!(v["record"]["swap"]["old_sn"], "RK3A0008");
    assert_eq!(v["record"]["swap"]["new_sn"], "RK3A0009");
    assert_eq!(v["record"]["history"][1]["action"], "swapped");
    assert_eq!(rr3_dispatch(&swap).unwrap_err().code, "usage");
}
