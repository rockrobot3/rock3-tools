// SPDX-License-Identifier: Apache-2.0
//! 返修故障码与换板流转测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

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
    assert_eq!(
        (
            v["record"]["status"].as_str(),
            v["record"]["swap"]["new_sn"].as_str()
        ),
        (Some("replaced"), Some("RK3A0009"))
    );
    assert_eq!(v["record"]["history"][1]["action"], "swapped");
    assert_eq!(rr3_dispatch(&swap).unwrap_err().code, "usage");
}

#[test]
fn rma_bad_ledger_diag() {
    let dir = rr3_tmp("rmabadled");
    let led = dir.join("rma.jsonl");
    std::fs::write(&led, "{bad\n").unwrap();
    let led_s = led.to_string_lossy().into_owned();
    let swap: Vec<String> = vec![
        "rma".into(),
        "swap".into(),
        "--records".into(),
        led_s.clone(),
        "--rma-id".into(),
        "RMA-2026-0001".into(),
        "--new-sn".into(),
        "RK3A0101".into(),
        "--operator".into(),
        "op-02".into(),
    ];
    let fault: Vec<String> = vec![
        "rma".into(),
        "fault".into(),
        "--records".into(),
        led_s,
        "--rma-id".into(),
        "RMA-2026-0001".into(),
        "--code".into(),
        "AUDIO_LOOP".into(),
        "--operator".into(),
        "op-02".into(),
    ];
    for argv in [swap, fault] {
        let err = rr3_dispatch(&argv).unwrap_err();
        assert_eq!(err.code, "config");
        assert!(err.msg.contains("第 1 行"));
    }
}
