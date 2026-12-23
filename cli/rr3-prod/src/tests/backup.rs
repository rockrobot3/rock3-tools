// SPDX-License-Identifier: Apache-2.0
//! 记录备份与恢复测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const LEDGER: &str = r#"{"sn":"RK3A0001","action":"test"}
{"sn":"RK3A0002","action":"label"}
"#;

#[test]
fn backup_restore_ok() {
    let dir = rr3_tmp("bak");
    let src = dir.join("ledger.jsonl");
    let bak = dir.join("backup.json");
    let out = dir.join("restored.jsonl");
    std::fs::write(&src, LEDGER).unwrap();
    let argv: Vec<String> = vec![
        "backup".into(),
        "--source".into(),
        src.to_string_lossy().into_owned(),
        "--out".into(),
        bak.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["line_count"], 2);
    let argv: Vec<String> = vec![
        "restore".into(),
        "--backup".into(),
        bak.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["line_count"], 2);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), LEDGER);
}

#[test]
fn restore_bad_count() {
    let dir = rr3_tmp("bakbad");
    let bak = dir.join("backup.json");
    let out = dir.join("restored.jsonl");
    std::fs::write(
        &bak,
        r#"{"schema":"rock3.backup.v1","line_count":2,"lines":["{\"sn\":\"RK3A0001\"}"]}"#,
    )
    .unwrap();
    let argv: Vec<String> = vec![
        "restore".into(),
        "--backup".into(),
        bak.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(
        &bak,
        "{\"schema\":\"rock3.backup.v1\",\"line_count\":2,\"lines\":[\"{}\"]}",
    )
    .unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("行数"));
    assert!(!out.exists());
}
