// SPDX-License-Identifier: Apache-2.0
//! 批量状态机测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

fn rr3_args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn batch_flow_ok() {
    let dir = rr3_tmp("batchok");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\nRK3A0002\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    let init = rr3_args(&["batch", "init", "--plan", &plan_s, "--state", &state_s]);
    let out = rr3_dispatch(&init).unwrap();
    assert!(out.contains("items=2"));
    assert_eq!(rr3_dispatch(&init).unwrap_err().code, "usage");
    let missing = dir.join("no-plan.txt");
    let missing_s = missing.to_string_lossy().into_owned();
    let state2 = dir.join("b2.json");
    let state2_s = state2.to_string_lossy().into_owned();
    let miss = rr3_args(&["batch", "init", "--plan", &missing_s, "--state", &state2_s]);
    let e = rr3_dispatch(&miss).unwrap_err();
    assert_eq!(e.code, "io");
    assert!(
        e.msg.contains("读取批量计划失败") && e.msg.contains("no-plan.txt"),
        "读错须带路径与原因: {}",
        e.msg
    );
    let next = rr3_args(&["batch", "next", "--state", &state_s, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&next).unwrap()).unwrap();
    assert_eq!(v["sn"], "RK3A0001");
    let fin = rr3_args(&[
        "batch",
        "finish",
        "--state",
        &state_s,
        "--sn",
        "RK3A0001",
        "--status",
        "quarantined",
        "--note",
        "audio loop",
        "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&fin).unwrap()).unwrap();
    assert_eq!(v["batch"]["items"][0]["status"], "quarantined");
    assert_eq!(v["batch"]["items"][0]["attempts"], 1);
    let next2: serde_json::Value = serde_json::from_str(&rr3_dispatch(&next).unwrap()).unwrap();
    assert_eq!(next2["sn"], "RK3A0002");
    let bad = rr3_args(&[
        "batch", "finish", "--state", &state_s, "--sn", "RK3A0002", "--status", "passed",
    ]);
    assert!(rr3_dispatch(&bad).is_ok());
    let done = rr3_args(&["batch", "next", "--state", &state_s, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&done).unwrap()).unwrap();
    assert_eq!(v["done"], true);
}

#[test]
fn batch_running_not_done() {
    let dir = rr3_tmp("batchrun");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    let next = rr3_args(&["batch", "next", "--state", &state_s]);
    assert!(rr3_dispatch(&next).unwrap().contains("RK3A0001"));
    let e = rr3_dispatch(&next).unwrap_err();
    assert_eq!(e.code, "usage");
    assert!(e.msg.contains("运行中"), "{e:?}");
}

#[test]
fn batch_retry_ok() {
    let dir = rr3_tmp("batchretry");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    let next = rr3_args(&["batch", "next", "--state", &state_s]);
    rr3_dispatch(&next).unwrap();
    let fin = rr3_args(&[
        "batch", "finish", "--state", &state_s, "--sn", "RK3A0001", "--status", "failed", "--note",
        "retry me",
    ]);
    rr3_dispatch(&fin).unwrap();
    let retry = rr3_args(&[
        "batch", "retry", "--state", &state_s, "--sn", "RK3A0001", "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&retry).unwrap()).unwrap();
    assert_eq!(v["batch"]["items"][0]["status"], "pending");
    assert_eq!(v["batch"]["items"][0]["attempts"], 1);
    let next_j = rr3_args(&["batch", "next", "--state", &state_s, "--json"]);
    let next2: serde_json::Value = serde_json::from_str(&rr3_dispatch(&next_j).unwrap()).unwrap();
    assert_eq!(next2["attempts"], 2);
    let q = rr3_args(&[
        "batch",
        "finish",
        "--state",
        &state_s,
        "--sn",
        "RK3A0001",
        "--status",
        "quarantined",
    ]);
    rr3_dispatch(&q).unwrap();
    assert_eq!(rr3_dispatch(&retry).unwrap_err().code, "usage");
}

#[test]
fn batch_summary_ok() {
    let dir = rr3_tmp("batchsum");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\nRK3A0002\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    let next = rr3_args(&["batch", "next", "--state", &state_s]);
    rr3_dispatch(&next).unwrap();
    rr3_dispatch(&rr3_args(&[
        "batch", "finish", "--state", &state_s, "--sn", "RK3A0001", "--status", "passed",
    ]))
    .unwrap();
    rr3_dispatch(&next).unwrap();
    rr3_dispatch(&rr3_args(&[
        "batch", "finish", "--state", &state_s, "--sn", "RK3A0002", "--status", "failed",
    ]))
    .unwrap();
    let sum = rr3_args(&["batch", "summary", "--state", &state_s, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&sum).unwrap()).unwrap();
    assert_eq!(v["total"], 2);
    assert_eq!(v["passed"], 1);
    assert_eq!(v["failed"], 1);
    assert_eq!(v["quarantined"], 0);
    assert_eq!(v["done"], 2);
    assert_eq!(v["retried"], 0);
    let missing = rr3_args(&["batch", "summary", "--state", &format!("{state_s}.nope")]);
    let err = rr3_dispatch(&missing).unwrap_err();
    assert_eq!(err.code, "io");
    assert!(err.msg.contains("读取批量状态失败"));
    assert!(err.msg.contains(".nope"));
    let tampered = dir.join("tampered.json");
    let doc = serde_json::json!({
        "schema": "rock3.batch.v1",
        "items": [{"sn": "RK3A0001", "status": "failed", "attempts": 4}],
    });
    std::fs::write(&tampered, doc.to_string()).unwrap();
    let argv = rr3_args(&["batch", "summary", "--state", &tampered.to_string_lossy()]);
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    let corrupt = dir.join("corrupt.json");
    std::fs::write(&corrupt, "{bad").unwrap();
    let argv = rr3_args(&["batch", "summary", "--state", &corrupt.to_string_lossy()]);
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("解析失败:"));
}

#[test]
fn batch_lock_busy() {
    let dir = rr3_tmp("batchlock");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    let lock = format!("{state_s}.lock");
    std::fs::write(&lock, "busy").unwrap();
    let next = rr3_args(&["batch", "next", "--state", &state_s]);
    let busy = rr3_dispatch(&next).unwrap_err();
    assert_eq!(busy.code, "io");
    assert!(busy.msg.contains("占用") && busy.msg.contains(&lock));
    std::fs::remove_file(&lock).unwrap();
    assert!(rr3_dispatch(&next).unwrap().contains("批量领取 PASS"));
    assert!(!std::path::Path::new(&lock).exists());
    let blocker = dir.join("notdir");
    std::fs::write(&blocker, "x").unwrap();
    let bad_state = format!("{}/b.json", blocker.display());
    let bad = rr3_args(&["batch", "next", "--state", &bad_state]);
    let err = rr3_dispatch(&bad).unwrap_err();
    assert_eq!(err.code, "io");
    assert!(err.msg.contains("创建批量锁目录失败"), "{}", err.msg);
}

#[test]
fn batch_lock_stale_takeover() {
    let dir = rr3_tmp("batchstale");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    let lock = format!("{state_s}.lock");
    let dead = serde_json::json!({
        "schema": crate::batch::RR3_BATCH_LOCK_SCHEMA,
        "pid": u32::MAX,
        "host": crate::batch::rr3_batch_host().unwrap(),
        "unix": 1u64,
    });
    std::fs::write(&lock, dead.to_string()).unwrap();
    let out = rr3_dispatch(&rr3_args(&["batch", "next", "--state", &state_s])).unwrap();
    assert!(out.contains("批量领取 PASS"), "{out}");
    assert!(!std::path::Path::new(&lock).exists());
    let audit = std::fs::read_to_string(format!("{state_s}.audit.jsonl")).unwrap();
    assert!(
        audit.contains("batch_lock_stolen") && audit.contains(&u32::MAX.to_string()),
        "死 pid 锁接管须落审计: {audit}"
    );
}

#[test]
fn batch_lock_hb_expired() {
    let dir = rr3_tmp("batchhb");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    let lock = format!("{state_s}.lock");
    let doc = serde_json::json!({
        "schema": crate::batch::RR3_BATCH_LOCK_SCHEMA,
        "pid": std::process::id(),
        "host": crate::batch::rr3_batch_host().unwrap(),
        "unix": 1u64,
    });
    std::fs::write(&lock, doc.to_string()).unwrap();
    let f = std::fs::OpenOptions::new().write(true).open(&lock).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    f.set_modified(old).unwrap();
    let out = rr3_dispatch(&rr3_args(&["batch", "next", "--state", &state_s])).unwrap();
    assert!(out.contains("批量领取 PASS"), "{out}");
    let audit = std::fs::read_to_string(format!("{state_s}.audit.jsonl")).unwrap();
    assert!(audit.contains("batch_lock_stolen"), "{audit}");
}

#[test]
fn batch_unlock_force() {
    let dir = rr3_tmp("batchunlock");
    let state = dir.join("batch.json");
    let state_s = state.to_string_lossy().into_owned();
    let lock = format!("{state_s}.lock");
    std::fs::write(&lock, "busy").unwrap();
    let no_force = rr3_args(&[
        "batch",
        "unlock",
        "--state",
        &state_s,
        "--confirm",
        &state_s,
    ]);
    assert_eq!(rr3_dispatch(&no_force).unwrap_err().code, "usage");
    let wrong = rr3_args(&[
        "batch",
        "unlock",
        "--state",
        &state_s,
        "--force",
        "--confirm",
        "wrong",
    ]);
    assert_eq!(rr3_dispatch(&wrong).unwrap_err().code, "usage");
    let ok = rr3_args(&[
        "batch",
        "unlock",
        "--state",
        &state_s,
        "--force",
        "--confirm",
        &state_s,
    ]);
    assert!(rr3_dispatch(&ok).unwrap().contains("批量解锁 PASS"));
    assert!(!std::path::Path::new(&lock).exists());
    let audit = std::fs::read_to_string(format!("{state_s}.audit.jsonl")).unwrap();
    assert!(audit.contains("batch_lock_forced"), "{audit}");
    assert!(rr3_dispatch(&ok).unwrap().contains("无锁文件"));
}

#[test]
fn batch_concurrent_init_single_winner() {
    let dir = rr3_tmp("batchrace");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let plan_s = plan_s.clone();
        let state_s = state_s.clone();
        let barrier = barrier.clone();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            rr3_dispatch(&rr3_args(&[
                "batch", "init", "--plan", &plan_s, "--state", &state_s,
            ]))
            .is_ok()
        }));
    }
    let wins = handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .filter(|ok| *ok)
        .count();
    assert_eq!(wins, 1, "并发 init 必须恰一胜");
    assert!(!std::path::Path::new(&format!("{state_s}.lock")).exists());
}

#[test]
fn batch_bad_plan() {
    let dir = rr3_tmp("batchbad");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    std::fs::write(&plan, "RK3A0001\nRK3A0001\n").unwrap();
    let argv = rr3_args(&["batch", "init", "--plan", &plan_s, "--state", &state_s]);
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(&plan, "\n  \n").unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
}

#[test]
fn batch_running_needs_since() {
    let dir = rr3_tmp("batchsince");
    let state = dir.join("batch.json");
    let state_s = state.to_string_lossy().into_owned();
    let doc = r#"{"schema":"rock3.batch.v1","items":[{"sn":"RK3A0001","status":"running","attempts":1}]}"#;
    std::fs::write(&state, doc).unwrap();
    let argv = rr3_args(&["batch", "summary", "--state", &state_s]);
    let e = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(e.code, "config");
    assert!(e.msg.contains("字段/约束非法"), "{}", e.msg);
    let stale = r#"{"schema":"rock3.batch.v1","items":[{"sn":"RK3A0001","status":"pending","attempts":0,"running_since_unix":100}]}"#;
    std::fs::write(&state, stale).unwrap();
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
}
