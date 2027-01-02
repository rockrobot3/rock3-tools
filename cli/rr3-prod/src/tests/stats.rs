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
fn stats_capacity() {
    let dir = rr3_tmp("statscap");
    let ledger = dir.join("scan.jsonl");
    std::fs::write(&ledger, LEDGER).unwrap();
    let led_s = ledger.to_string_lossy().into_owned();
    let argv: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        led_s.clone(),
        "--target-per-hour".into(),
        "60".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["capacity"]["target_per_hour"], 60);
    assert_eq!(v["capacity"]["cycle_ms"], 20000);
    assert_eq!(v["capacity"]["stations_needed"], 1);
    let txt: Vec<String> = argv[..argv.len() - 1].to_vec();
    let out = rr3_dispatch(&txt).unwrap();
    assert!(out.contains("target=60 cycle_ms=20000 stations_needed=1"));
    let zero: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        led_s.clone(),
        "--target-per-hour".into(),
        "0".into(),
    ];
    assert_eq!(rr3_dispatch(&zero).unwrap_err().code, "usage");
    let bad: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        led_s,
        "--target-per-hour".into(),
        "abc".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "usage");
    let flat = dir.join("flat.jsonl");
    std::fs::write(&flat, LEDGER.lines().take(1).collect::<Vec<_>>().join("\n")).unwrap();
    let flat_s = flat.to_string_lossy().into_owned();
    let no_span: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        flat_s,
        "--target-per-hour".into(),
        "60".into(),
    ];
    let err = rr3_dispatch(&no_span).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("跨度为 0"));
    let tight = dir.join("tight.jsonl");
    let rows: String = [100u64, 100, 101]
        .iter()
        .enumerate()
        .map(|(i, ts)| {
            format!(
                "{{\"ts\":{ts},\"station\":\"ft-01\",\"sku\":\"pi4b-solo\",\"channel\":\"factory\",\"sn\":\"RK3A000{}\",\"action\":\"test\",\"result\":\"accepted\"}}",
                i + 1
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&tight, rows).unwrap();
    let tight_s = tight.to_string_lossy().into_owned();
    let cap: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        tight_s,
        "--target-per-hour".into(),
        "10811".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&cap).unwrap()).unwrap();
    assert_eq!(v["capacity"]["cycle_ms"], 333);
    assert_eq!(v["capacity"]["stations_needed"], 2);
}

/// 高吞吐亚毫秒节拍：cycle_ms 向下取整为 0，但跨度非 0 不得误判“跨度为 0”。
#[test]
fn stats_capacity_sub_ms() {
    let dir = rr3_tmp("statssub");
    let ledger = dir.join("scan.jsonl");
    let rows: String = (0..1500u64)
        .map(|i| {
            let ts = if i == 0 { 100 } else { 101 };
            format!(
                "{{\"ts\":{ts},\"station\":\"ft-01\",\"sku\":\"pi4b-solo\",\"channel\":\"factory\",\"sn\":\"RK3A{:04}\",\"action\":\"test\",\"result\":\"accepted\"}}",
                i + 1
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&ledger, rows).unwrap();
    let argv: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--target-per-hour".into(),
        "3600".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["total"], 1500);
    assert_eq!(v["span_s"], 1);
    assert_eq!(v["capacity"]["cycle_ms"], 0);
    assert_eq!(v["capacity"]["stations_needed"], 1);
}

#[test]
fn stats_capacity_overflow() {
    let dir = rr3_tmp("statscapovf");
    let ledger = dir.join("scan.jsonl");
    let lo = "{\"ts\":0,\"station\":\"ft-01\",\"sku\":\"pi4b-solo\",\"channel\":\"factory\",\"sn\":\"RK3A0001\",\"action\":\"test\",\"result\":\"accepted\"}";
    let hi = format!(
        "{{\"ts\":{},\"station\":\"ft-01\",\"sku\":\"pi4b-solo\",\"channel\":\"factory\",\"sn\":\"RK3A0002\",\"action\":\"test\",\"result\":\"accepted\"}}",
        u64::MAX
    );
    std::fs::write(&ledger, format!("{lo}\n{hi}\n")).unwrap();
    let argv: Vec<String> = vec![
        "stats".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--target-per-hour".into(),
        u64::MAX.to_string(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["capacity"]["stations_needed"], u64::MAX);
}

/// 统计读台账须持同锁：与追加写互斥，避免读到半写行误报“解析失败”。
#[test]
fn stats_waits_for_ledger_lock() {
    let dir = rr3_tmp("statslock");
    let ledger = dir.join("scan.jsonl");
    std::fs::write(&ledger, LEDGER).unwrap();
    let led_s = ledger.to_string_lossy().into_owned();
    let lk = crate::fleet::rr3_ledger_lock(&led_s).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let led_t = led_s.clone();
    let h = std::thread::spawn(move || {
        let argv: Vec<String> = vec!["stats".into(), "--ledger".into(), led_t, "--json".into()];
        tx.send(rr3_dispatch(&argv)).unwrap();
    });
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(150))
            .is_err(),
        "持锁期间统计不得读半写台账"
    );
    drop(lk);
    let res = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
    h.join().unwrap();
    let v: serde_json::Value = serde_json::from_str(&res.unwrap()).unwrap();
    assert_eq!(v["total"], 3);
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
