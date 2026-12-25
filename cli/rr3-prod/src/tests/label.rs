// SPDX-License-Identifier: Apache-2.0
//! 标签导出与防泄密测试（S47-5）。

use super::prod::rr3_unit_json;
use super::rr3_tmp;
use crate::args::rr3_dispatch;

fn rr3_args(rest: &[&str]) -> Vec<String> {
    rest.iter().map(|s| s.to_string()).collect()
}

fn rr3_ledger(tag: &str, rows: &str) -> (std::path::PathBuf, String) {
    let dir = rr3_tmp(tag);
    let recs = dir.join("records.jsonl");
    std::fs::write(&recs, rows).unwrap();
    (dir, recs.to_string_lossy().into_owned())
}

#[test]
fn label_export_ok() {
    let rows = format!(
        "{}\n{}\n",
        rr3_unit_json("RK3A0001", "pi4b-solo", "active"),
        rr3_unit_json("RK3A0002", "rk3566-zero3", "active")
    );
    let (dir, recs) = rr3_ledger("lblok", &rows);
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    let text = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
        "--date",
        "2026-12-24",
    ]))
    .unwrap();
    assert!(text.contains("标签导出 PASS: count=2"));
    let raw = std::fs::read_to_string(&out).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(doc["schema"], "rock3.label.v1");
    assert_eq!(doc["count"], 2);
    let first = &doc["labels"][0];
    assert_eq!(first["sn"], "RK3A0001");
    assert_eq!(
        first["qr_payload"],
        "rock3://unit?sn=RK3A0001&sku=pi4b-solo&hw=revA&batch=B2612&fw=0.0.8"
    );
    assert_eq!(first["date"], "2026-12-24");
    assert!(!raw.contains("sha256:"));
}

#[test]
fn label_batch_filter() {
    let second = rr3_unit_json("RK3A0002", "pi4b-solo", "active").replace("B2612", "B2701");
    let rows = format!(
        "{}\n{second}\n",
        rr3_unit_json("RK3A0001", "pi4b-solo", "active")
    );
    let (dir, recs) = rr3_ledger("lblbat", &rows);
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    let text = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
        "--batch",
        "B2701",
    ]))
    .unwrap();
    assert!(text.contains("标签导出 PASS: count=1"));
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(doc["labels"][0]["sn"], "RK3A0002");
    assert!(doc["labels"][0].get("date").is_none());
    let miss = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
        "--batch",
        "B9999",
    ]))
    .unwrap_err();
    assert_eq!(miss.code, "config");
}

#[test]
fn label_bad_date_and_usage() {
    let rows = format!("{}\n", rr3_unit_json("RK3A0001", "pi4b-solo", "active"));
    let (dir, recs) = rr3_ledger("lbldate", &rows);
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    let bad = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
        "--date",
        "2026/12/24",
    ]))
    .unwrap_err();
    assert_eq!(bad.code, "usage");
    for d in [
        "2026-13-01",
        "2026-02-30",
        "0000-00-00",
        "2025-02-29",
        "2100-02-29",
    ] {
        let e = rr3_dispatch(&rr3_args(&[
            "label",
            "export",
            "--records",
            &recs,
            "--out",
            &out_s,
            "--date",
            d,
        ]))
        .unwrap_err();
        assert_eq!(e.code, "usage", "{d}: {e:?}");
        assert!(e.msg.contains("YYYY-MM-DD"), "{d}: {e:?}");
    }
    let sub = rr3_dispatch(&rr3_args(&["label", "check"])).unwrap_err();
    assert_eq!(sub.code, "usage");
}

#[test]
fn label_write_err_keeps_path() {
    let rows = format!("{}\n", rr3_unit_json("RK3A0001", "pi4b-solo", "active"));
    let (dir, recs) = rr3_ledger("lblwerr", &rows);
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, "x").unwrap();
    let out = blocker.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    let e = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
    ]))
    .unwrap_err();
    assert_eq!(e.code, "io");
    assert!(e.msg.contains(&out_s), "写错须保留路径: {}", e.msg);
    assert!(e.msg.contains("失败"), "写错须保留原因: {}", e.msg);
}

#[test]
fn label_leap_date_ok() {
    let rows = format!("{}\n", rr3_unit_json("RK3A0001", "pi4b-solo", "active"));
    let (dir, recs) = rr3_ledger("lblleap", &rows);
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    for d in ["2024-02-29", "2000-02-29"] {
        let text = rr3_dispatch(&rr3_args(&[
            "label",
            "export",
            "--records",
            &recs,
            "--out",
            &out_s,
            "--date",
            d,
        ]))
        .unwrap();
        assert!(text.contains("标签导出 PASS"), "{d}: {text}");
    }
}

#[test]
fn label_bad_batch_chars() {
    let rows = rr3_unit_json("RK3A0001", "pi4b-solo", "active").replace("B2612", "B 2612");
    let (dir, recs) = rr3_ledger("lblchar", &format!("{rows}\n"));
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    let err = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
    ]))
    .unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("非法字符"));
}

#[test]
fn label_bad_batch_arg() {
    let rows = format!("{}\n", rr3_unit_json("RK3A0001", "pi4b-solo", "active"));
    let (dir, recs) = rr3_ledger("lblarg", &rows);
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    for b in ["B 2612", "B&x"] {
        let e = rr3_dispatch(&rr3_args(&[
            "label",
            "export",
            "--records",
            &recs,
            "--out",
            &out_s,
            "--batch",
            b,
        ]))
        .unwrap_err();
        assert_eq!(e.code, "usage", "{b}: {e:?}");
        assert!(e.msg.contains("批次"), "{b}: {e:?}");
        assert!(!out.exists());
    }
    let empty = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
        "--batch",
        "",
    ]))
    .unwrap_err();
    assert_eq!(empty.code, "usage");
    assert!(!out.exists());
}

#[test]
fn label_corrupt_ledger() {
    let (dir, recs) = rr3_ledger("lblbad", "{not-json}\n");
    let out = dir.join("labels.json");
    let out_s = out.to_string_lossy().into_owned();
    let err = rr3_dispatch(&rr3_args(&[
        "label",
        "export",
        "--records",
        &recs,
        "--out",
        &out_s,
    ]))
    .unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 1 行"));
}
