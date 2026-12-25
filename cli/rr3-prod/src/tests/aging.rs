// SPDX-License-Identifier: Apache-2.0
//! 老化循环记录校验与登记测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

pub(super) const AGING_VALID: &str = r#"{"schema":"rock3.aging.v1","sku":"pi4b-solo","sn":"RK3A0001","station":"aging-01","test_limits_profile":"pi4b-full","started_unix":1798000000,"finished_unix":1798003600,"cycles":2,"interval_s":1800,"overall":"pass","samples":[{"cycle":1,"ts":1798001800,"verdict":"pass","metrics":[{"name":"soc_temp_c","value":48.2,"unit":"c"}]},{"cycle":2,"ts":1798003600,"verdict":"pass"}]}"#;

fn aging_argv(sub: &str, file: &std::path::Path, json: bool) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        "aging".into(),
        sub.into(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
    ];
    if json {
        argv.push("--json".into());
    }
    argv
}

#[test]
fn aging_check_ok() {
    let dir = rr3_tmp("agok");
    let file = dir.join("aging.json");
    std::fs::write(&file, AGING_VALID).unwrap();
    let out = rr3_dispatch(&aging_argv("check", &file, true)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0001");
    assert_eq!(v["record"]["samples"].as_array().unwrap().len(), 2);
    assert!(rr3_dispatch(&aging_argv("check", &file, false))
        .unwrap()
        .contains("老化记录校验 PASS"));
}

#[test]
fn aging_check_bad() {
    let dir = rr3_tmp("agbad");
    let file = dir.join("bad.json");
    let cases = [
        AGING_VALID.replace(
            "\"verdict\":\"pass\",\"metrics\"",
            "\"verdict\":\"skip\",\"metrics\"",
        ),
        AGING_VALID.replace("\"cycle\":2", "\"cycle\":3"),
        AGING_VALID.replace("\"ts\":1798001800", "\"ts\":1797999999"),
        AGING_VALID.replace(
            "\"cycle\":2,\"ts\":1798003600,\"verdict\":\"pass\"",
            "\"cycle\":2,\"ts\":1798003600,\"verdict\":\"fail\"",
        ),
        AGING_VALID.replace("\"sku\":\"pi4b-solo\"", "\"sku\":\"unknown-sku\""),
        AGING_VALID.replace("\"name\":\"soc_temp_c\"", "\"name\":\"Bad Name\""),
    ];
    for bad in cases {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(
            rr3_dispatch(&aging_argv("check", &file, false))
                .unwrap_err()
                .code,
            "config"
        );
    }
    std::fs::write(&file, "{not-json}").unwrap();
    assert_eq!(
        rr3_dispatch(&aging_argv("check", &file, false))
            .unwrap_err()
            .code,
        "config"
    );
    let missing = dir.join("nope.json");
    assert_eq!(
        rr3_dispatch(&aging_argv("check", &missing, false))
            .unwrap_err()
            .code,
        "io"
    );
    let argv: Vec<String> = vec!["aging".into(), "emit".into()];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
}

#[test]
fn aging_add_ok() {
    let dir = rr3_tmp("agadd");
    let file = dir.join("aging.json");
    let ledger = dir.join("aging.jsonl");
    std::fs::write(&file, AGING_VALID).unwrap();
    let led_s = ledger.to_string_lossy().into_owned();
    let add: Vec<String> = vec![
        "aging".into(),
        "add".into(),
        "--records".into(),
        led_s.clone(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&add).unwrap()).unwrap();
    assert_eq!(v["record"]["sn"], "RK3A0001");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
    assert_eq!(rr3_dispatch(&add).unwrap_err().code, "usage");
    let broken = dir.join("broken.jsonl");
    std::fs::write(&broken, "{bad\n").unwrap();
    let bad: Vec<String> = vec![
        "aging".into(),
        "add".into(),
        "--records".into(),
        broken.to_string_lossy().into_owned(),
        "--file".into(),
        file.to_string_lossy().into_owned(),
    ];
    let err = rr3_dispatch(&bad).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 1 行"));
}

#[test]
fn aging_report_ok() {
    let dir = rr3_tmp("agrep");
    let ledger = dir.join("aging.jsonl");
    let mut second: serde_json::Value = serde_json::from_str(AGING_VALID).unwrap();
    second["sn"] = "RK3A0002".into();
    second["overall"] = "fail".into();
    second["samples"][0]["verdict"] = "fail".into();
    second["samples"][1]["verdict"] = "skip".into();
    second["samples"][1]["operator"] = "op-01".into();
    second["samples"][1]["note"] = "人工确认跳过".into();
    std::fs::write(&ledger, format!("{AGING_VALID}\n{second}\n")).unwrap();
    let led_s = ledger.to_string_lossy().into_owned();
    let argv: Vec<String> = vec![
        "aging".into(),
        "report".into(),
        "--records".into(),
        led_s.clone(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    let r = &v["report"];
    assert_eq!(r["total"], 2);
    assert_eq!(r["pass"], 1);
    assert_eq!(r["fail"], 1);
    assert_eq!(r["quarantine"], 0);
    assert_eq!(r["pass_bp"], 5000);
    assert_eq!(r["cycles"], 4);
    assert_eq!(r["samples"], 4);
    assert_eq!(r["sample_fail"], 1);
    assert_eq!(r["sample_skip"], 1);
    assert_eq!(r["by_sku"]["pi4b-solo"], 2);
    let txt: Vec<String> = argv[..argv.len() - 1].to_vec();
    assert!(rr3_dispatch(&txt)
        .unwrap()
        .contains("老化汇总 PASS: total=2"));
    std::fs::write(&ledger, format!("{AGING_VALID}\n{{bad\n")).unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 2 行解析失败"));
    std::fs::write(&ledger, AGING_VALID.replace("\"cycles\":2", "\"cycles\":0")).unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 1 行字段/约束非法"));
    std::fs::write(&ledger, format!("{AGING_VALID}\n{AGING_VALID}\n")).unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(
        err.msg.contains("重复 SN") && err.msg.contains("RK3A0001"),
        "重复 SN 不得重复计账: {}",
        err.msg
    );
    std::fs::write(&ledger, "").unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let miss: Vec<String> = vec!["aging".into(), "report".into()];
    assert_eq!(rr3_dispatch(&miss).unwrap_err().code, "usage");
}

#[test]
fn aging_report_cycles_sat() {
    let dir = rr3_tmp("agrepsat");
    let ledger = dir.join("aging.jsonl");
    let mut a: serde_json::Value = serde_json::from_str(AGING_VALID).unwrap();
    a["cycles"] = serde_json::json!(u64::MAX);
    a["samples"][1]["cycle"] = serde_json::json!(u64::MAX);
    let mut b = a.clone();
    b["sn"] = "RK3A0002".into();
    std::fs::write(&ledger, format!("{a}\n{b}\n")).unwrap();
    let argv: Vec<String> = vec![
        "aging".into(),
        "report".into(),
        "--records".into(),
        ledger.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["report"]["cycles"], u64::MAX);
}
