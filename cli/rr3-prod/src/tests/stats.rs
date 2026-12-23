// SPDX-License-Identifier: Apache-2.0
//! 扫码流水统计测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const LEDGER: &str = r#"{"ts":100,"station":"ft-01","sku":"pi4b-solo","channel":"factory","sn":"RK3A0001","action":"test","result":"accepted"}
{"ts":130,"station":"ft-01","sku":"pi4b-solo","channel":"factory","sn":"RK3A0002","action":"test","result":"accepted"}
{"ts":160,"station":"ft-02","sku":"rk3566-zero3","channel":"factory","sn":"RK3A0003","action":"label","result":"accepted"}
"#;

#[test]
fn stats_ok() {
    let dir = rr3_tmp("statsok");
    let ledger = dir.join("scan.jsonl");
    std::fs::write(&ledger, LEDGER).unwrap();
    let argv: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["schema"], "rock3.scan-stats.v1");
    assert_eq!(v["total"], 3);
    assert_eq!(v["span_s"], 60);
    assert_eq!(v["by_action"]["test"], 2);
    assert_eq!(v["by_station"]["ft-02"], 1);
    assert_eq!(v["by_station_span_s"]["ft-01"], 30);
    assert_eq!(v["by_station_span_s"]["ft-02"], 0);
}

#[test]
fn stats_bad_fields() {
    let dir = rr3_tmp("statsbad");
    let ledger = dir.join("scan.jsonl");
    let led_s = ledger.to_string_lossy().into_owned();
    let argv: Vec<String> = vec!["stats".into(), "--ledger".into(), led_s];
    let cases = [
        (
            LEDGER.replace("\"channel\":\"factory\"", "\"channel\":\"canary\""),
            "channel",
        ),
        (
            LEDGER.replace("\"sku\":\"pi4b-solo\"", "\"sku\":\"unknown-sku\""),
            "sku",
        ),
        (
            LEDGER.replace("\"station\":\"ft-01\"", "\"station\":\"FT_01\""),
            "station",
        ),
        (
            LEDGER.replace("\"action\":\"test\"", "\"action\":\"delete\""),
            "action",
        ),
        (
            LEDGER.replace("\"result\":\"accepted\"", "\"result\":\"rejected\""),
            "result",
        ),
    ];
    for (bad, field) in cases {
        std::fs::write(&ledger, bad).unwrap();
        let err = rr3_dispatch(&argv).unwrap_err();
        assert_eq!(err.code, "config");
        assert!(err.msg.contains("第 1 行字段非法"));
        assert!(err.msg.contains(field));
    }
    std::fs::write(&ledger, format!("{LEDGER}{{bad\n")).unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 4 行解析失败"));
}

#[test]
fn stats_empty() {
    let dir = rr3_tmp("statsempty");
    let ledger = dir.join("scan.jsonl");
    std::fs::write(&ledger, "").unwrap();
    let argv: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
}
