// SPDX-License-Identifier: Apache-2.0
//! 装箱清单与出厂门测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const PROV: &str = r#"{"schema":"rock3.provisioning.v1","sku":"pi4b-solo","hw_rev":"revA","sn":"RK3A0001","batch":"B2612","work_order":"WO-001","station":"st-01","channel":"factory","device_key_ref":"sha256:0011223344556677","wifi_mac":"AA:BB:CC:DD:EE:01","factory_profile":"pi-periph-base","test_limits_profile":"pi4b-full","calibration_timestamp":1798000000,"calibration_version":"1.0.0","calibration":{"oled_contrast":128}}"#;

const TEST: &str = r#"{"schema":"rock3.factory-tests.v1","sku":"pi4b-solo","sn":"RK3A0001","station":"ft-01","test_limits_profile":"pi4b-full","started_unix":1798000000,"finished_unix":1798000042,"overall":"pass","items":[{"name":"audio.loopback","kind":"auto","verdict":"pass","measured":0.021,"unit":"rms"}]}"#;

fn pack_args(
    provs: &std::path::Path,
    tests: &std::path::Path,
    out: &std::path::Path,
) -> Vec<String> {
    vec![
        "pack".into(),
        "list".into(),
        "--provisions".into(),
        provs.to_string_lossy().into_owned(),
        "--tests".into(),
        tests.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--json".into(),
    ]
}

#[test]
fn pack_list_ok() {
    let dir = rr3_tmp("packok");
    let provs = dir.join("prov.jsonl");
    let tests = dir.join("tests.jsonl");
    let out = dir.join("packing.json");
    std::fs::write(&provs, format!("{PROV}\n")).unwrap();
    std::fs::write(&tests, format!("{TEST}\n")).unwrap();
    let argv = pack_args(&provs, &tests, &out);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["packing"]["count"], 1);
    assert_eq!(v["packing"]["items"][0]["sn"], "RK3A0001");
    assert_eq!(v["packing"]["items"][0]["test_profile"], "pi4b-full");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(saved["schema"], "rock3.packing.v1");
    let bad: Vec<String> = vec!["pack".into(), "emit".into()];
    assert_eq!(rr3_dispatch(&bad).unwrap_err().code, "usage");
}

#[test]
fn pack_gate_blocks() {
    let dir = rr3_tmp("packgate");
    let provs = dir.join("prov.jsonl");
    let tests = dir.join("tests.jsonl");
    let out = dir.join("packing.json");
    std::fs::write(&provs, format!("{PROV}\n")).unwrap();
    std::fs::write(
        &tests,
        format!("{}\n", TEST.replace("RK3A0001", "RK3A0002")),
    )
    .unwrap();
    let argv = pack_args(&provs, &tests, &out);
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(
        &tests,
        format!(
            "{}\n",
            TEST.replace("\"overall\":\"pass\"", "\"overall\":\"quarantine\"")
        ),
    )
    .unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(&tests, format!("{TEST}\n")).unwrap();
    std::fs::write(
        &tests,
        format!(
            "{}\n",
            TEST.replace("\"sku\":\"pi4b-solo\"", "\"sku\":\"zero3w-solo\"")
        ),
    )
    .unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(
        &tests,
        format!(
            "{}\n",
            TEST.replace(
                "\"test_limits_profile\":\"pi4b-full\"",
                "\"test_limits_profile\":\"pi4b-basic\""
            )
        ),
    )
    .unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(&tests, format!("{TEST}\n")).unwrap();
    std::fs::write(&provs, format!("{PROV}\n{PROV}\n")).unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(&provs, "").unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    assert!(!out.exists());
}
