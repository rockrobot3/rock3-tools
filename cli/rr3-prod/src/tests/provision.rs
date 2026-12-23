// SPDX-License-Identifier: Apache-2.0
//! 供给与校准记录校验测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const PROV_VALID: &str = r#"{
  "schema": "rock3.provisioning.v1",
  "sku": "pi4b-solo",
  "hw_rev": "revA",
  "sn": "RK3A0001",
  "batch": "B2612",
  "work_order": "WO-001",
  "station": "st-01",
  "channel": "factory",
  "device_key_ref": "sha256:0011223344556677",
  "wifi_mac": "AA:BB:CC:DD:EE:01",
  "factory_profile": "pi-periph-base",
  "test_limits_profile": "pi4b-full",
  "calibration_timestamp": 1798000000,
  "calibration_version": "1.0.0",
  "calibration": {
    "mic_baseline": { "rms": 0.012, "noise_floor": 0.004 },
    "mic_geometry": "dual-40mm",
    "rail_adc": { "scale": 1.02, "offset": -3.0, "thresholds": [4.5, 5.0, 5.5] },
    "servo_trim": { "pan": 0.0, "tilt": -0.02 },
    "oled_contrast": 128,
    "locale": "zh-CN",
    "timezone": "Asia/Shanghai"
  }
}"#;

fn prov_argv(file: &std::path::Path, json: bool) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        "provision".into(),
        "check".into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
    ];
    if json {
        argv.push("--json".into());
    }
    argv
}

#[test]
fn prov_check_ok() {
    let dir = rr3_tmp("provok");
    let file = dir.join("prov.json");
    std::fs::write(&file, PROV_VALID).unwrap();
    let out = rr3_dispatch(&prov_argv(&file, true)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0001");
    assert_eq!(v["record"]["calibration"]["oled_contrast"], 128);
    assert!(rr3_dispatch(&prov_argv(&file, false))
        .unwrap()
        .contains("供给记录校验 PASS"));
}

#[test]
fn prov_check_bad() {
    let dir = rr3_tmp("provbad");
    let file = dir.join("prov.json");
    let cases = [
        PROV_VALID.replace("AA:BB:CC:DD:EE:01", "aa:bb:cc:dd:ee:01"),
        PROV_VALID.replace("sha256:0011223344556677", "-----BEGIN PRIVATE KEY-----"),
        PROV_VALID.replace("\"oled_contrast\": 128", "\"oled_contrast\": 256"),
        PROV_VALID.replace("\"channel\": \"factory\"", "\"channel\": \"canary\""),
        PROV_VALID.replace(
            "\"calibration_version\": \"1.0.0\"",
            "\"calibration_version\": \"v1\"",
        ),
        PROV_VALID.replace(
            "\"batch\": \"B2612\",",
            "\"batch\": \"B2612\", \"token\": \"x\",",
        ),
    ];
    for bad in cases {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(
            rr3_dispatch(&prov_argv(&file, false)).unwrap_err().code,
            "config"
        );
    }
    let argv: Vec<String> = vec!["provision".into(), "nope".into()];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
}

#[test]
fn prov_add_show_ok() {
    let dir = rr3_tmp("provadd");
    let rec = dir.join("prov.json");
    let led = dir.join("prov.jsonl");
    let led_s = led.to_string_lossy().into_owned();
    let rec_s = rec.to_string_lossy().into_owned();
    std::fs::write(&rec, PROV_VALID).unwrap();
    let add: Vec<String> = vec![
        "provision".into(),
        "add".into(),
        "--records".into(),
        led_s.clone(),
        "--file".into(),
        rec_s.clone(),
    ];
    assert!(rr3_dispatch(&add).unwrap().contains("供给登记 PASS"));
    assert_eq!(rr3_dispatch(&add).unwrap_err().code, "usage");
    let other = PROV_VALID.replace("RK3A0001", "RK3A0002");
    std::fs::write(&rec, other).unwrap();
    assert_eq!(rr3_dispatch(&add).unwrap_err().code, "usage");
    std::fs::write(&rec, PROV_VALID).unwrap();
    let show: Vec<String> = vec![
        "provision".into(),
        "show".into(),
        "--records".into(),
        led_s.clone(),
        "--sn".into(),
        "RK3A0001".into(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&show).unwrap()).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0001");
    let miss: Vec<String> = vec![
        "provision".into(),
        "show".into(),
        "--records".into(),
        led_s.clone(),
        "--sn".into(),
        "RK3A9999".into(),
    ];
    assert_eq!(rr3_dispatch(&miss).unwrap_err().code, "usage");
    let dup = dir.join("dup.jsonl");
    let line = std::fs::read_to_string(&led).unwrap();
    std::fs::write(&dup, format!("{line}{line}")).unwrap();
    let bad: Vec<String> = vec![
        "provision".into(),
        "show".into(),
        "--records".into(),
        dup.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0001".into(),
    ];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "config");
}
