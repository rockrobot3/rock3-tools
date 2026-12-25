// SPDX-License-Identifier: Apache-2.0
//! 记录备份与恢复测试。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

const LEDGER: &str = r#"{"sn":"RK3A0001","action":"test"}
{"sn":"RK3A0002","action":"label"}
"#;

#[test]
fn backup_restore_ok() {
    let dir = rr3_tmp("bak");
    let src = dir.join("ledger.jsonl");
    let bak = dir.join("backup.json");
    let out = dir.join("restored.jsonl");
    std::fs::write(&src, LEDGER).unwrap();
    let argv: Vec<String> = vec![
        "backup".into(),
        "--source".into(),
        src.to_string_lossy().into_owned(),
        "--out".into(),
        bak.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["line_count"], 2);
    let argv: Vec<String> = vec![
        "restore".into(),
        "--backup".into(),
        bak.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&argv).unwrap()).unwrap();
    assert_eq!(v["line_count"], 2);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), LEDGER);
    let missing = dir.join("no-such.jsonl");
    let miss: Vec<String> = vec![
        "backup".into(),
        "--source".into(),
        missing.to_string_lossy().into_owned(),
        "--out".into(),
        bak.to_string_lossy().into_owned(),
    ];
    let e = rr3_dispatch(&miss).unwrap_err();
    assert_eq!(e.code, "io");
    assert!(
        e.msg.contains("读取记录失败") && e.msg.contains("no-such.jsonl"),
        "读错须带路径与原因: {}",
        e.msg
    );
    let bad_out = dir.join("as-dir");
    std::fs::create_dir_all(&bad_out).unwrap();
    let bad: Vec<String> = vec![
        "restore".into(),
        "--backup".into(),
        bak.to_string_lossy().into_owned(),
        "--out".into(),
        bad_out.to_string_lossy().into_owned(),
    ];
    let e = rr3_dispatch(&bad).unwrap_err();
    assert_eq!(e.code, "io");
    assert!(
        e.msg.contains("原子写入失败") && e.msg.contains("as-dir"),
        "写错须带路径与底层原因: {}",
        e.msg
    );
}

#[test]
fn restore_bad_count() {
    let dir = rr3_tmp("bakbad");
    let bak = dir.join("backup.json");
    let out = dir.join("restored.jsonl");
    std::fs::write(
        &bak,
        r#"{"schema":"rock3.backup.v1","line_count":2,"lines":["{\"sn\":\"RK3A0001\"}"]}"#,
    )
    .unwrap();
    let argv: Vec<String> = vec![
        "restore".into(),
        "--backup".into(),
        bak.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
    ];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "config");
    std::fs::write(
        &bak,
        "{\"schema\":\"rock3.backup.v1\",\"line_count\":2,\"lines\":[\"{}\"]}",
    )
    .unwrap();
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("行数"));
    assert!(!out.exists());
}

/// 恢复须持目标台账锁：并发追加进程与恢复同锁，避免 rename 换 inode 后写者落空丢行。
#[test]
fn restore_waits_for_ledger_lock() {
    let dir = rr3_tmp("baklock");
    let bak = dir.join("backup.json");
    let out = dir.join("restored.jsonl");
    std::fs::write(
        &bak,
        r#"{"schema":"rock3.backup.v1","line_count":1,"lines":["{\"sn\":\"RK3A0001\"}"]}"#,
    )
    .unwrap();
    let out_s = out.to_string_lossy().into_owned();
    let lk = crate::fleet::rr3_ledger_lock(&out_s).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let bak_s = bak.to_string_lossy().into_owned();
    let out_t = out_s.clone();
    let h = std::thread::spawn(move || {
        let argv: Vec<String> = vec![
            "restore".into(),
            "--backup".into(),
            bak_s,
            "--out".into(),
            out_t,
        ];
        tx.send(rr3_dispatch(&argv)).unwrap();
    });
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(150))
            .is_err(),
        "持锁期间恢复不得抢写"
    );
    drop(lk);
    let res = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
    h.join().unwrap();
    assert_eq!(res.unwrap().lines().count(), 1);
}

#[test]
fn restore_rejects_multiline_line() {
    let dir = rr3_tmp("baknl");
    let bak = dir.join("backup.json");
    let out = dir.join("restored.jsonl");
    std::fs::write(&out, "{\"sn\":\"KEEP\"}\n").unwrap();
    let doc = serde_json::json!({
        "schema": "rock3.backup.v1",
        "line_count": 1,
        "lines": ["{\n}"],
    });
    std::fs::write(&bak, doc.to_string()).unwrap();
    let argv: Vec<String> = vec![
        "restore".into(),
        "--backup".into(),
        bak.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
    ];
    let err = rr3_dispatch(&argv).unwrap_err();
    assert_eq!(err.code, "config");
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "{\"sn\":\"KEEP\"}\n",
        "非法备份不得覆盖既有台账"
    );
}
