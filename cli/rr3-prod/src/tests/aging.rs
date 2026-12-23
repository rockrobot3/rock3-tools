// SPDX-License-Identifier: Apache-2.0
//! 老化循环记录校验与登记测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const AGING_VALID: &str = r#"{"schema":"rock3.aging.v1","sku":"pi4b-solo","sn":"RK3A0001","station":"aging-01","test_limits_profile":"pi4b-full","started_unix":1798000000,"finished_unix":1798003600,"cycles":2,"interval_s":1800,"overall":"pass","samples":[{"cycle":1,"ts":1798001800,"verdict":"pass","metrics":[{"name":"soc_temp_c","value":48.2,"unit":"c"}]},{"cycle":2,"ts":1798003600,"verdict":"pass"}]}"#;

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
