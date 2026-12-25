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
fn rma_closed_time_consistent() {
    let dir = rr3_tmp("rmactime");
    let file = dir.join("rma.json");
    let file_s = file.to_string_lossy().into_owned();
    let argv: Vec<String> = vec![
        "rma".into(),
        "check".into(),
        "--file".into(),
        file_s.clone(),
    ];
    let no_time = RMA_VALID.replace("\"status\": \"replaced\",", "\"status\": \"closed\",");
    std::fs::write(&file, no_time).unwrap();
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "config", "closed 缺 closed_unix 须拒");
    assert!(e.msg.contains("约束非法"), "{}", e.msg);
    let early_time = RMA_VALID.replace(
        "\"status\": \"replaced\",",
        "\"status\": \"open\",\n  \"closed_unix\": 1798001800,",
    );
    std::fs::write(&file, early_time).unwrap();
    assert_eq!(
        rr3_dispatch(&argv).unwrap_err().code,
        "config",
        "open 带 closed_unix 须拒"
    );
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
    let codes: Vec<String> = (0..17).map(|i| format!("\"F{i}\"")).collect();
    let many = RMA_VALID.replace(
        "\"fault_codes\": [\"I2C_TIMEOUT\"]",
        &format!("\"fault_codes\": [{}]", codes.join(",")),
    );
    std::fs::write(&file, many).unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let wrong_old = RMA_VALID.replace("\"old_sn\": \"RK3A0001\"", "\"old_sn\": \"RK3A0002\"");
    std::fs::write(&file, wrong_old).unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let early = RMA_VALID.replace("\"ts\": 1798001000", "\"ts\": 1798000999");
    std::fs::write(&file, early).unwrap();
    assert_eq!(
        rr3_dispatch(&argv).unwrap_err().code,
        "config",
        "履历事件时间戳早于 received_unix 应拒"
    );
    let late = RMA_VALID.replace("\"ts\": 1798001800", "\"ts\": 1798001801");
    std::fs::write(&file, late).unwrap();
    assert_eq!(
        rr3_dispatch(&argv).unwrap_err().code,
        "config",
        "履历事件时间戳晚于 updated_unix 应拒"
    );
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
    let broken = dir.join("broken.jsonl");
    std::fs::write(&broken, format!("{line}{{bad\n")).unwrap();
    let bad_line: Vec<String> = vec![
        "rma".into(),
        "list".into(),
        "--records".into(),
        broken.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0006".into(),
    ];
    let err = rr3_dispatch(&bad_line).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 2 行"));
    let missing = dir.join("no-such.jsonl");
    let miss: Vec<String> = vec![
        "rma".into(),
        "list".into(),
        "--records".into(),
        missing.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0006".into(),
    ];
    let err = rr3_dispatch(&miss).unwrap_err();
    assert_eq!(err.code, "io");
    assert!(
        err.msg.contains("读取返修库失败") && err.msg.contains("no-such.jsonl"),
        "读错须带路径与原因: {}",
        err.msg
    );
}
