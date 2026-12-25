// SPDX-License-Identifier: Apache-2.0
//! 装箱清单与出厂门测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

pub(super) const PROV: &str = r#"{"schema":"rock3.provisioning.v1","sku":"pi4b-solo","hw_rev":"revA","sn":"RK3A0001","batch":"B2612","work_order":"WO-001","station":"st-01","channel":"factory","device_key_ref":"sha256:0011223344556677","wifi_mac":"AA:BB:CC:DD:EE:01","factory_profile":"pi-periph-base","test_limits_profile":"pi4b-full","calibration_timestamp":1798000000,"calibration_version":"1.0.0","calibration":{"oled_contrast":128}}"#;

pub(super) const TEST: &str = r#"{"schema":"rock3.factory-tests.v1","sku":"pi4b-solo","sn":"RK3A0001","station":"ft-01","test_limits_profile":"pi4b-full","started_unix":1798000000,"finished_unix":1798000042,"overall":"pass","items":[{"name":"audio.loopback","kind":"auto","verdict":"pass","measured":0.021,"unit":"rms"}]}"#;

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

fn pack_scan_args(packing: &std::path::Path, sn: &str, ledger: &std::path::Path) -> Vec<String> {
    vec![
        "pack".into(),
        "scan".into(),
        "--packing".into(),
        packing.to_string_lossy().into_owned(),
        "--sn".into(),
        sn.into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
        "--json".into(),
    ]
}

#[test]
fn pack_scan_ok() {
    let dir = rr3_tmp("packscan");
    let provs = dir.join("prov.jsonl");
    let tests = dir.join("tests.jsonl");
    let packing = dir.join("packing.json");
    let ledger = dir.join("pack-scan.jsonl");
    std::fs::write(&provs, format!("{PROV}\n")).unwrap();
    std::fs::write(&tests, format!("{TEST}\n")).unwrap();
    rr3_dispatch(&pack_args(&provs, &tests, &packing)).unwrap();
    let ok = pack_scan_args(&packing, "RK3A0001", &ledger);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&ok).unwrap()).unwrap();
    assert_eq!(v["scan"]["sn"], "RK3A0001");
    assert_eq!(v["scan"]["sku"], "pi4b-solo");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
    let dup = rr3_dispatch(&ok).unwrap_err();
    assert_eq!(dup.code, "usage");
    let miss = pack_scan_args(&packing, "RK3A9999", &ledger);
    assert_eq!(rr3_dispatch(&miss).unwrap_err().code, "config");
    let bad_ledger = dir.join("bad.jsonl");
    std::fs::write(&bad_ledger, "{not-json}\n").unwrap();
    let err = rr3_dispatch(&pack_scan_args(&packing, "RK3A0001", &bad_ledger)).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 1 行"));
}

#[test]
fn pack_scan_bad_packing() {
    let dir = rr3_tmp("packbad");
    let packing = dir.join("packing.json");
    let ledger = dir.join("pack-scan.jsonl");
    let bad_count = r#"{"schema":"rock3.packing.v1","count":2,"items":[{"sn":"RK3A0001","sku":"pi4b-solo","batch":"B2612","channel":"factory","wifi_mac":"AA:BB:CC:DD:EE:01","test_profile":"pi4b-full"}]}"#;
    std::fs::write(&packing, bad_count).unwrap();
    assert_eq!(
        rr3_dispatch(&pack_scan_args(&packing, "RK3A0001", &ledger))
            .unwrap_err()
            .code,
        "config"
    );
    let dup = r#"{"schema":"rock3.packing.v1","count":2,"items":[{"sn":"RK3A0001","sku":"pi4b-solo","batch":"B2612","channel":"factory","wifi_mac":"AA:BB:CC:DD:EE:01","test_profile":"pi4b-full"},{"sn":"RK3A0001","sku":"pi4b-solo","batch":"B2612","channel":"factory","wifi_mac":"AA:BB:CC:DD:EE:01","test_profile":"pi4b-full"}]}"#;
    std::fs::write(&packing, dup).unwrap();
    assert_eq!(
        rr3_dispatch(&pack_scan_args(&packing, "RK3A0001", &ledger))
            .unwrap_err()
            .code,
        "config"
    );
    let one = r#"{"schema":"rock3.packing.v1","count":1,"items":[{"sn":"RK3A0001","sku":"pi4b-solo","batch":"B2612","channel":"factory","wifi_mac":"AA:BB:CC:DD:EE:01","test_profile":"pi4b-full"}]}"#;
    for (old, new) in [
        ("\"batch\":\"B2612\"", "\"batch\":\"B 2612\""),
        ("\"sku\":\"pi4b-solo\"", "\"sku\":\"evil\""),
        ("\"channel\":\"factory\"", "\"channel\":\"canary\""),
        (
            "\"wifi_mac\":\"AA:BB:CC:DD:EE:01\"",
            "\"wifi_mac\":\"aa:bb\"",
        ),
        ("\"sn\":\"RK3A0001\"", "\"sn\":\"bad\""),
    ] {
        std::fs::write(&packing, one.replace(old, new)).unwrap();
        assert_eq!(
            rr3_dispatch(&pack_scan_args(&packing, "RK3A0001", &ledger))
                .unwrap_err()
                .code,
            "config",
            "{new}"
        );
    }
    std::fs::write(&packing, "{not-json}").unwrap();
    assert_eq!(
        rr3_dispatch(&pack_scan_args(&packing, "RK3A0001", &ledger))
            .unwrap_err()
            .code,
        "config"
    );
    let missing = dir.join("nope.json");
    assert_eq!(
        rr3_dispatch(&pack_scan_args(&missing, "RK3A0001", &ledger))
            .unwrap_err()
            .code,
        "io"
    );
}
