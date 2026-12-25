// SPDX-License-Identifier: Apache-2.0
//! 升级计划校验测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

pub(super) const PLAN_VALID: &str = r#"{
  "schema": "rock3.upgrade.v1",
  "plan_id": "UPG-2026-0001",
  "cohort_digest": "sha256:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
  "target_version": "0.0.8",
  "manifest_digest": "sha256:ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100",
  "signature_ref": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "preflight": {
    "backup_config": true,
    "backup_calibration": true,
    "verify_manifest": true,
    "verify_signature": true,
    "min_free_bytes": 536870912,
    "power_ok": true
  },
  "health_gate": {
    "boot_timeout_s": 60,
    "service_ok": true,
    "error_budget": 0,
    "self_check": true,
    "smoke": true
  },
  "rollback": {"auto_pause": true, "auto_rollback": true, "max_failures": 1},
  "steps": [
    {"stage": "canary", "devices": 5, "status": "passed", "failures": 0},
    {"stage": "full", "devices": 500, "status": "pending", "failures": 0}
  ]
}"#;

#[test]
fn upgrade_check_ok() {
    let dir = rr3_tmp("upgok");
    let file = dir.join("plan.json");
    std::fs::write(&file, PLAN_VALID).unwrap();
    let argv: Vec<String> = vec![
        "upgrade".into(),
        "check".into(),
        "--plan".into(),
        file.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["plan"]["plan_id"], "UPG-2026-0001");
    assert_eq!(v["plan"]["steps"].as_array().unwrap().len(), 2);
}

#[test]
fn upgrade_check_bad() {
    let dir = rr3_tmp("upgbad");
    let file = dir.join("plan.json");
    let bad = PLAN_VALID.replace("\"power_ok\": true", "\"power_ok\": false");
    std::fs::write(&file, bad).unwrap();
    let argv: Vec<String> = vec![
        "upgrade".into(),
        "check".into(),
        "--plan".into(),
        file.to_string_lossy().into_owned(),
    ];
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("预检"));
    let dup_stage = PLAN_VALID.replace("\"stage\": \"full\"", "\"stage\": \"canary\"");
    std::fs::write(&file, dup_stage).unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("步骤"));
    let jumped = PLAN_VALID
        .replace("\"status\": \"passed\"", "\"status\": \"pending\"")
        .replace(
            "\"stage\": \"full\", \"devices\": 500, \"status\": \"pending\"",
            "\"stage\": \"full\", \"devices\": 500, \"status\": \"passed\"",
        );
    std::fs::write(&file, jumped).unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(
        err.msg.contains("步骤"),
        "前置阶段未 passed 而后阶段已推进的计划应拒: {}",
        err.msg
    );
}

#[test]
fn upgrade_step_ok() {
    let dir = rr3_tmp("upgstep");
    let file = dir.join("plan.json");
    std::fs::write(&file, PLAN_VALID).unwrap();
    let path = file.to_string_lossy().into_owned();
    let step: Vec<String> = vec![
        "upgrade".into(),
        "step".into(),
        "--plan".into(),
        path.clone(),
        "--stage".into(),
        "full".into(),
        "--status".into(),
        "passed".into(),
        "--failures".into(),
        "0".into(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&step).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["plan"]["steps"][1]["status"], "passed");
    assert!(v["plan"]["steps"][1]["ended_unix"].is_u64());
    let over: Vec<String> = vec![
        "upgrade".into(),
        "step".into(),
        "--plan".into(),
        path,
        "--stage".into(),
        "canary".into(),
        "--status".into(),
        "passed".into(),
        "--failures".into(),
        "2".into(),
    ];
    assert_eq!(rr3_dispatch(&over).unwrap_err().code, "config");
}

#[test]
fn upgrade_stage_gate() {
    let dir = rr3_tmp("upggate");
    let file = dir.join("plan.json");
    std::fs::write(&file, PLAN_VALID).unwrap();
    let path = file.to_string_lossy().into_owned();
    let over: Vec<String> = vec![
        "upgrade".into(),
        "step".into(),
        "--plan".into(),
        path.clone(),
        "--stage".into(),
        "full".into(),
        "--status".into(),
        "running".into(),
        "--failures".into(),
        "2".into(),
    ];
    assert_eq!(rr3_dispatch(&over).unwrap_err().code, "config");
    let pending = PLAN_VALID.replace(
        "\"stage\": \"canary\", \"devices\": 5, \"status\": \"passed\"",
        "\"stage\": \"canary\", \"devices\": 5, \"status\": \"pending\"",
    );
    std::fs::write(&file, pending).unwrap();
    let adv: Vec<String> = vec![
        "upgrade".into(),
        "step".into(),
        "--plan".into(),
        path,
        "--stage".into(),
        "full".into(),
        "--status".into(),
        "running".into(),
        "--failures".into(),
        "0".into(),
    ];
    assert_eq!(rr3_dispatch(&adv).unwrap_err().code, "config");
}

#[test]
fn upgrade_step_keep_order() {
    let dir = rr3_tmp("upgord");
    let file = dir.join("plan.json");
    std::fs::write(&file, PLAN_VALID).unwrap();
    let path = file.to_string_lossy().into_owned();
    let step = |stage: &str, status: &str| -> Vec<String> {
        vec![
            "upgrade".into(),
            "step".into(),
            "--plan".into(),
            path.clone(),
            "--stage".into(),
            stage.into(),
            "--status".into(),
            status.into(),
            "--failures".into(),
            "0".into(),
        ]
    };
    rr3_dispatch(&step("full", "passed")).unwrap();
    let e = rr3_dispatch(&step("canary", "pending")).unwrap_err();
    assert_eq!(e.code, "config");
    assert!(
        e.msg.contains("回退") || e.msg.contains("顺序"),
        "{}",
        e.msg
    );
    let chk: Vec<String> = vec![
        "upgrade".into(),
        "check".into(),
        "--plan".into(),
        path.clone(),
    ];
    assert!(rr3_dispatch(&chk).is_ok(), "拒写后计划文件须仍可校验");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["steps"][0]["status"], "passed");
}

fn upgrade_step_args(path: &str, stage: &str, status: &str) -> Vec<String> {
    vec![
        "upgrade".into(),
        "step".into(),
        "--plan".into(),
        path.into(),
        "--stage".into(),
        stage.into(),
        "--status".into(),
        status.into(),
        "--failures".into(),
        "0".into(),
        "--json".into(),
    ]
}

#[test]
fn upgrade_no_regress() {
    let dir = rr3_tmp("upgback");
    let file = dir.join("plan.json");
    std::fs::write(&file, PLAN_VALID).unwrap();
    let path = file.to_string_lossy().into_owned();
    for bad in ["pending", "running", "paused"] {
        let e = rr3_dispatch(&upgrade_step_args(&path, "canary", bad)).unwrap_err();
        assert_eq!(e.code, "config");
        assert!(e.msg.contains("回退"), "{bad}: {}", e.msg);
    }
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["steps"][0]["status"], "passed");
    let out = rr3_dispatch(&upgrade_step_args(&path, "canary", "rolled_back")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["plan"]["steps"][0]["status"], "rolled_back");
    assert!(v["plan"]["steps"][0]["started_unix"].is_u64());
    assert!(v["plan"]["steps"][0]["ended_unix"].is_u64());
}

#[test]
fn upgrade_time_shape() {
    let dir = rr3_tmp("upgshape");
    let file = dir.join("plan.json");
    let path = file.to_string_lossy().into_owned();
    let chk: Vec<String> = vec!["upgrade".into(), "check".into(), "--plan".into(), path];
    let full = "\"stage\": \"full\", \"devices\": 500, \"status\": \"pending\", \"failures\": 0";
    let bads = [
        full.replace("\"failures\": 0", "\"failures\": 0, \"started_unix\": 100"),
        full.replace("\"status\": \"pending\"", "\"status\": \"running\"")
            .replace(
                "\"failures\": 0",
                "\"failures\": 0, \"started_unix\": 100, \"ended_unix\": 200",
            ),
        full.replace("\"status\": \"pending\"", "\"status\": \"passed\"")
            .replace("\"failures\": 0", "\"failures\": 0, \"ended_unix\": 200"),
        full.replace("\"status\": \"pending\"", "\"status\": \"running\""),
    ];
    for bad in bads {
        let text = PLAN_VALID.replace(full, &bad);
        assert_ne!(text, PLAN_VALID);
        std::fs::write(&file, &text).unwrap();
        let e = rr3_dispatch(&chk).unwrap_err();
        assert_eq!(e.code, "config");
        assert!(e.msg.contains("步骤"), "{}", e.msg);
    }
}

#[test]
fn upgrade_step_time() {
    let dir = rr3_tmp("upgtime");
    let file = dir.join("plan.json");
    std::fs::write(&file, PLAN_VALID).unwrap();
    let path = file.to_string_lossy().into_owned();
    let out = rr3_dispatch(&upgrade_step_args(&path, "full", "running")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(v["plan"]["steps"][1]["started_unix"].is_u64());
    assert!(v["plan"]["steps"][1]["ended_unix"].is_null());
    let out = rr3_dispatch(&upgrade_step_args(&path, "full", "pending")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(v["plan"]["steps"][1]["started_unix"].is_null());
    assert!(v["plan"]["steps"][1]["ended_unix"].is_null());
    let seeded = PLAN_VALID.replace(
        "\"stage\": \"full\", \"devices\": 500, \"status\": \"pending\", \"failures\": 0",
        "\"stage\": \"full\", \"devices\": 500, \"status\": \"passed\", \"failures\": 0, \"started_unix\": 100, \"ended_unix\": 200",
    );
    std::fs::write(&file, seeded).unwrap();
    let out = rr3_dispatch(&upgrade_step_args(&path, "full", "passed")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["plan"]["steps"][1]["started_unix"], 100);
    assert_eq!(v["plan"]["steps"][1]["ended_unix"], 200);
    let out = rr3_dispatch(&upgrade_step_args(&path, "full", "rolled_back")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["plan"]["steps"][1]["started_unix"], 100);
    assert!(v["plan"]["steps"][1]["ended_unix"].as_u64().unwrap() > 200);
}
