// SPDX-License-Identifier: Apache-2.0
//! diag 子命令单测（`commands/diag.rs` 子模块）：参数/脱敏/诊断包往返与拒绝面。

use super::*;

#[test]
fn diag_rejects_args() {
    assert!(rr3_diag_out(&[]).is_err());
    assert!(rr3_diag_out(&["--out".into()]).is_err());
    assert!(rr3_diag_out(&["--x".into(), "d".into()]).is_err());
    assert!(rr3_diag_out(&["--out".into(), "".into()]).is_err());
    assert!(rr3_diag_out(&["--out".into(), "--json".into()]).is_err());
    assert_eq!(
        rr3_diag_out(&["--out".into(), "/tmp/d".into()]).unwrap(),
        PathBuf::from("/tmp/d")
    );
}

#[test]
fn diag_masks_secrets() {
    let v = json!({
        "token": "abc",
        "nested": {"api_key": "k", "msg": "key sk-abcdef123456 token=xyz"},
        "max_tokens": 3,
        "items": ["password:pw", 7],
    });
    let m = rr3_diag_mask_json(&v);
    assert_eq!(m["token"], "***");
    assert_eq!(m["nested"]["api_key"], "***");
    assert_eq!(m["nested"]["msg"], "key sk-*** token=***");
    assert_eq!(m["max_tokens"], 3, "非密钥键不误伤");
    assert_eq!(m["items"][0], "password:***");
    assert_eq!(m["items"][1], 7);
    let text = m.to_string();
    assert!(!text.contains("sk-abcdef123456") && !text.contains("token=xyz"));
}

/// 固定 `.{name}.tmp` 被目录占据时诊断件落盘不得卡死（S49-431）。
#[test]
fn diag_tmp_dir_collision() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".status.json.tmp")).unwrap();
    let v = rr3_diag_store(&dir, "status.json", b"{\"ok\":true}\n").unwrap();
    assert_eq!(v["name"], "status.json");
    assert_eq!(
        std::fs::read(dir.join("status.json")).unwrap(),
        b"{\"ok\":true}\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn diag_units_read_redacted() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-units-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rr3-act.log"), "a token=abc\nb\n").unwrap();
    std::fs::write(dir.join("other.log"), "ignore\n").unwrap();
    let v = rr3_diag_units(&dir);
    assert_eq!(v["available"], true);
    let act = v["units"]["rr3-act"].as_array().expect("rr3-act 行集");
    assert_eq!(act.len(), 2);
    assert!(act[0].as_str().unwrap().contains("token=***"));
    assert!(
        v["units"].get("other").is_none(),
        "非 rr3-<小写> 文件不入包"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let empty = rr3_diag_units(&dir.join("absent"));
    assert_eq!(empty["available"], false, "目录读不到不得冒称无单元日志");
    assert!(empty["reason"].as_str().unwrap().contains("读单元日志目录"));
    assert!(empty["units"].as_object().unwrap().is_empty());
}

/// 日志路径不是目录（普通文件）时同样如实报不可读，不折成空表。
#[test]
fn diag_units_dir_err() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-notdir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("notdir");
    std::fs::write(&file, "x").unwrap();
    let v = rr3_diag_units(&file);
    assert_eq!(v["available"], false);
    assert!(v["reason"].as_str().unwrap().contains("读单元日志目录"));
    assert!(v["units"].as_object().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn diag_reports_reasons() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-reasons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let missing = rr3_diag_selftest(&dir);
    assert_eq!(missing["available"], json!(false));
    assert!(missing["reason"].as_str().unwrap().contains("读自检尾失败"));
    std::fs::write(dir.join("selftest.json"), "{bad").unwrap();
    let corrupt = rr3_diag_selftest(&dir);
    assert_eq!(corrupt["available"], json!(false));
    assert!(corrupt["reason"]
        .as_str()
        .unwrap()
        .contains("自检尾解析失败"));
    std::fs::create_dir_all(dir.join("audit.jsonl")).unwrap();
    let audit = rr3_diag_audit(&dir);
    assert_eq!(audit["available"], json!(false), "不可读不得冒称可得");
    assert!(audit["reason"].as_str().unwrap().contains("读审计尾失败"));
    assert!(audit["lines"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 输出目录为符号链接时拒（不跟随、防诊断包落点越界）。
#[cfg(unix)]
#[test]
fn diag_out_symlink_rej() {
    let base = std::env::temp_dir().join(format!("rr3-diag-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let target = base.join("target");
    std::fs::create_dir_all(&target).unwrap();
    let link = base.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let e = rr3_diag_prep(&link).unwrap_err();
    assert!(e.contains("符号链接"), "拒因: {e}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn diag_sha_known() {
    assert_eq!(
        rr3_diag_sha(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn diag_refuses_nonempty() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-nonempty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("keep"), "x").unwrap();
    assert!(rr3_diag_prep(&dir).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn diag_fake_rrd(bus: &Path) {
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    let listener = UnixListener::bind(bus).unwrap();
    std::thread::spawn(move || {
        for _ in 0..7 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.contains("rr3.ctl.logs") {
                json!({"result": {"lines": ["token=abc", "ok"]}}).to_string()
            } else {
                json!({"result": {}}).to_string()
            };
            let payload =
                rr_ipc::rr3_body_encode(rr_ipc::Rr3PayloadType::Response, body.as_bytes());
            let frame = rr_ipc::Rr3Frame {
                header: rr_ipc::Rr3Header {
                    opcode: rr_ipc::opcode::SEND,
                    flags: 0,
                    trace_id: 0,
                    timestamp_ns: 0,
                    src_task: rr_bus::RR3_TASK_RRD,
                    dst_task: 0,
                    payload_len: payload.len() as u32,
                    payload_crc32: rr_ipc::rr3_crc32(&payload),
                },
                payload,
            };
            rr_ipc::rr3_frame_write(&mut stream, &frame).unwrap();
        }
    });
}

#[cfg(unix)]
#[test]
fn diag_export_roundtrip() {
    let base = std::env::temp_dir().join(format!("rr3-diag-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let bus = base.join("rr3-x.sock");
    diag_fake_rrd(&bus);
    let out = base.join("bundle");
    let args = vec!["--out".to_string(), out.to_string_lossy().into_owned()];
    let msg = rr3_diag_run(bus.to_str().unwrap(), &args).unwrap();
    assert!(msg.contains("诊断包已导出"), "{msg}");
    let man: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(man["schema_version"], 1);
    assert_eq!(man["files"].as_array().unwrap().len(), 10);
    assert!(out.join("flows.json").exists(), "流程账本读面须入诊断包");
    let logs = std::fs::read_to_string(out.join("logs.json")).unwrap();
    assert!(logs.contains("token=***") && !logs.contains("token=abc"));
    assert!(out.join("unit_logs.json").exists());
    let ul: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("unit_logs.json")).unwrap())
            .unwrap();
    assert_eq!(ul["available"], false, "无单元日志目录须如实申报不可得");
    let st: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("selftest.json")).unwrap()).unwrap();
    assert_eq!(st["available"], false, "无自检落盘如实申报缺失");
    let au: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("audit.json")).unwrap()).unwrap();
    assert_eq!(au["available"], false, "无审计尾如实申报缺失");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn diag_audit_reads_masked() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-au-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("audit.jsonl"),
        "{\"method\":\"rr3.ctl.ota\",\"detail\":\"token=abc\"}\n",
    )
    .unwrap();
    let v = rr3_diag_audit(&dir);
    assert_eq!(v["available"], true);
    let line = v["lines"][0].as_str().unwrap();
    assert!(line.contains("token=***") && !line.contains("token=abc"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn diag_selftest_reads_and_masks() {
    let dir = std::env::temp_dir().join(format!("rr3-diag-st-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rec = json!({"recorded_unix": 7, "verdict": "fail", "legs": [{"leg": "x", "reason": "token=abc"}]});
    std::fs::write(dir.join("selftest.json"), rec.to_string()).unwrap();
    let v = rr3_diag_selftest(&dir);
    assert_eq!(v["verdict"], "fail");
    assert_eq!(v["legs"][0]["reason"], "token=***");
    std::fs::write(dir.join("selftest.json"), "not-json").unwrap();
    assert_eq!(rr3_diag_selftest(&dir)["available"], false);
    let _ = std::fs::remove_dir_all(&dir);
}
