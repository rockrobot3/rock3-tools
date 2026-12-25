// SPDX-License-Identifier: Apache-2.0
//! 产测记录校验测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const REC_VALID: &str = r#"{
  "schema": "rock3.factory-tests.v1",
  "sku": "pi4b-solo",
  "sn": "RK3A0001",
  "station": "ft-01",
  "test_limits_profile": "pi4b-full",
  "started_unix": 1798000000,
  "finished_unix": 1798000042,
  "overall": "pass",
  "items": [
    {"name": "audio.loopback", "kind": "auto", "verdict": "pass", "measured": 0.021, "unit": "rms"},
    {"name": "case.appearance", "kind": "manual", "verdict": "pass", "operator": "op-01", "note": "外观无划伤"}
  ]
}"#;

#[test]
fn test_check_ok() {
    let dir = rr3_tmp("ftok");
    let file = dir.join("rec.json");
    std::fs::write(&file, REC_VALID).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["overall"], "pass");
    assert_eq!(v["record"]["items"][1]["operator"], "op-01");
}

#[test]
fn test_check_bad() {
    let dir = rr3_tmp("ftbad");
    let manual_missing = REC_VALID.replace("\"operator\": \"op-01\"", "\"operator\": \"\"");
    let file = dir.join("bad.json");
    std::fs::write(&file, manual_missing).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let fail_pass = REC_VALID.replace(
        "\"verdict\": \"pass\", \"measured\"",
        "\"verdict\": \"fail\", \"measured\"",
    );
    std::fs::write(&file, fail_pass).unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let auto_empty_op =
        REC_VALID.replace("\"unit\": \"rms\"", "\"unit\": \"rms\", \"operator\": \"\"");
    std::fs::write(&file, auto_empty_op).unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let missing = dir.join("no-such.json");
    let miss: Vec<String> = vec![
        "test".into(),
        "check".into(),
        "--file".into(),
        missing.to_string_lossy().into_owned(),
    ];
    let e = rr3_dispatch(&miss).unwrap_err();
    assert_eq!(e.code, "io");
    assert!(
        e.msg.contains("读取产测记录失败") && e.msg.contains("no-such.json"),
        "读错须带路径与原因: {}",
        e.msg
    );
}

#[test]
fn test_skip_auth() {
    let dir = rr3_tmp("ftskip");
    let file = dir.join("skip.json");
    let skip_no_auth = REC_VALID.replace(
        "\"name\": \"audio.loopback\", \"kind\": \"auto\", \"verdict\": \"pass\"",
        "\"name\": \"audio.loopback\", \"kind\": \"auto\", \"verdict\": \"skip\"",
    );
    std::fs::write(&file, &skip_no_auth).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let skip_auth = skip_no_auth.replace(
        "\"measured\": 0.021, \"unit\": \"rms\"",
        "\"operator\": \"op-02\", \"note\": \"夹具缺失，工位长授权跳过\"",
    );
    std::fs::write(&file, &skip_auth).unwrap();
    assert!(rr3_dispatch(&argv).unwrap().contains("产测记录校验 PASS"));
}

#[test]
fn test_add_ok() {
    let dir = rr3_tmp("ftadd");
    let rec = dir.join("rec.json");
    let ledger = dir.join("tests.jsonl");
    std::fs::write(&rec, REC_VALID).unwrap();
    let rec_s = rec.to_string_lossy().into_owned();
    let led_s = ledger.to_string_lossy().into_owned();
    let argv: Vec<String> = vec![
        "test".into(),
        "add".into(),
        "--records".into(),
        led_s.clone(),
        "--file".into(),
        rec_s.clone(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0001");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, "x").unwrap();
    let blocked = blocker.join("tests.jsonl");
    let blocked_s = blocked.to_string_lossy().into_owned();
    let bad: Vec<String> = vec![
        "test".into(),
        "add".into(),
        "--records".into(),
        blocked_s.clone(),
        "--file".into(),
        rec_s,
    ];
    let e = rr3_dispatch(&bad).unwrap_err();
    assert_eq!(e.code, "io");
    let dir_msg = e.msg.contains("创建台账锁目录失败") || e.msg.contains("创建记录目录失败");
    assert!(
        dir_msg && e.msg.contains(&blocked_s),
        "写错须保留路径与原因: {}",
        e.msg
    );
}

#[test]
fn test_yield_ok() {
    let dir = rr3_tmp("ftyield");
    let ledger = dir.join("tests.jsonl");
    let base: serde_json::Value = serde_json::from_str(REC_VALID).unwrap();
    let mut fail_rec = base.clone();
    fail_rec["sn"] = "RK3A0002".into();
    fail_rec["overall"] = "quarantine".into();
    fail_rec["items"][0]["verdict"] = "fail".into();
    fail_rec["items"][0]["error_code"] = "AUDIO_LOOP".into();
    std::fs::write(&ledger, format!("{base}\n{fail_rec}\n")).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "yield".into(),
        "--records".into(),
        ledger.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["total"], 2);
    assert_eq!(v["pass"], 1);
    assert_eq!(v["quarantine"], 1);
    assert_eq!(v["fpy_bp"], 5000);
    assert_eq!(v["pareto"][0][0], "AUDIO_LOOP");
    let dup = dir.join("dup.jsonl");
    std::fs::write(&dup, format!("{base}\n{base}\n")).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "yield".into(),
        "--records".into(),
        dup.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let broken = dir.join("broken.jsonl");
    std::fs::write(&broken, format!("{base}\n{{bad\n")).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "yield".into(),
        "--records".into(),
        broken.to_string_lossy().into_owned(),
    ];
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 2 行"));
}

const PROV_CAL: &str = r#"{"schema":"rock3.provisioning.v1","sku":"pi4b-solo","hw_rev":"revA","sn":"RK3A0001","batch":"B2612","work_order":"WO-001","station":"st-01","channel":"factory","device_key_ref":"sha256:0011223344556677","wifi_mac":"AA:BB:CC:DD:EE:01","factory_profile":"pi-periph-base","test_limits_profile":"pi4b-full","calibration_timestamp":1798000000,"calibration_version":"1.0.0","calibration":{"mic_baseline":{"rms":0.012,"noise_floor":0.004},"rail_adc":{"scale":1.02,"offset":-3.0},"oled_contrast":128}}"#;

#[test]
fn test_yield_cal() {
    let dir = rr3_tmp("ftycal");
    let ledger = dir.join("tests.jsonl");
    let provs = dir.join("prov.jsonl");
    let rec: serde_json::Value = serde_json::from_str(REC_VALID).unwrap();
    std::fs::write(&ledger, format!("{rec}\n")).unwrap();
    let mut second: serde_json::Value = serde_json::from_str(PROV_CAL).unwrap();
    second["sn"] = "RK3A0002".into();
    second["wifi_mac"] = "AA:BB:CC:DD:EE:02".into();
    second["calibration_version"] = "1.1.0".into();
    second["calibration"]["oled_contrast"] = 132.into();
    second["calibration"]["mic_baseline"]["rms"] = 0.014.into();
    std::fs::write(&provs, format!("{PROV_CAL}\n{second}\n")).unwrap();
    let argv: Vec<String> = vec![
        "test".into(),
        "yield".into(),
        "--records".into(),
        ledger.to_string_lossy().into_owned(),
        "--provisions".into(),
        provs.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["calibration"]["versions"]["1.0.0"], 1);
    assert_eq!(v["calibration"]["versions"]["1.1.0"], 1);
    assert_eq!(v["calibration"]["deviation"]["oled_contrast"]["min"], 128.0);
    assert_eq!(v["calibration"]["deviation"]["oled_contrast"]["span"], 4.0);
    assert_eq!(v["calibration"]["deviation"]["mic_rms"]["span"], 0.002);
    assert_eq!(v["calibration"]["deviation"]["rail_offset"]["span"], 0.0);
    assert!(v["calibration"]["deviation"].get("mic_floor").is_some());
    let missing = dir.join("nope.jsonl");
    let bad: Vec<String> = vec![
        "test".into(),
        "yield".into(),
        "--records".into(),
        ledger.to_string_lossy().into_owned(),
        "--provisions".into(),
        missing.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "io");
}

#[test]
fn test_yield_cal_span_sat() {
    let dir = rr3_tmp("ftycalsat");
    let ledger = dir.join("tests.jsonl");
    let rec: serde_json::Value = serde_json::from_str(REC_VALID).unwrap();
    std::fs::write(&ledger, format!("{rec}\n")).unwrap();
    let cases = [((1e308, -1e308), f64::MAX), ((1e308, 0.0), 1e308)];
    for (i, ((hi, lo), want)) in cases.into_iter().enumerate() {
        let provs = dir.join(format!("prov{i}.jsonl"));
        let mut a: serde_json::Value = serde_json::from_str(PROV_CAL).unwrap();
        a["calibration"]["rail_adc"]["scale"] = serde_json::json!(hi);
        let mut b = a.clone();
        b["sn"] = "RK3A0002".into();
        b["wifi_mac"] = "AA:BB:CC:DD:EE:02".into();
        b["calibration"]["rail_adc"]["scale"] = serde_json::json!(lo);
        std::fs::write(&provs, format!("{a}\n{b}\n")).unwrap();
        let argv: Vec<String> = vec![
            "test".into(),
            "yield".into(),
            "--records".into(),
            ledger.to_string_lossy().into_owned(),
            "--provisions".into(),
            provs.to_string_lossy().into_owned(),
            "--json".into(),
        ];
        let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
        let span = &v["calibration"]["deviation"]["rail_scale"]["span"];
        assert!(span.is_number(), "跨度须为有限数值: {span}");
        assert_eq!(span.as_f64(), Some(want));
    }
}
