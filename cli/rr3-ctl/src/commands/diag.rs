// SPDX-License-Identifier: Apache-2.0
//! `diag --out <目录>`：脱敏诊断包导出（S41-2c）。
//!
//! 从 rrd 现有 ctl 读口取状态/健康/计数/契约/装配/日志，聚合 per-unit 日志尾部，
//! 统一脱敏后落盘，并生成带 sha256 的 manifest.json（schema v1）。输出目录须不存在
//! 或为空——诊断包是证据，不覆盖已有现场。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::unit_log::{rr3_tail_lines, rr3_unit_name_ok};
use super::{rr3_ctl_ensure, rr3_ctl_query};

const RR3_DIAG_CTL: [(&str, &str, u64); 6] = [
    ("status.json", "status", 0),
    ("health.json", "health", 0),
    ("counters.json", "counters", 0),
    ("contracts.json", "contracts", 0),
    ("wiring.json", "wiring", 0),
    ("logs.json", "logs", RR3_DIAG_LOG_TAIL as u64),
];
const RR3_DIAG_LOG_TAIL: usize = 500;
const RR3_DIAG_UNIT_TAIL: usize = 200;
const RR3_DIAG_TAIL_BYTES: u64 = 64 * 1024;
const RR3_DIAG_SECRET_KEYS: [&str; 4] = ["token", "password", "secret", "api_key"];

fn rr3_diag_out(args: &[String]) -> Result<PathBuf, String> {
    let [flag, dir] = args else {
        return Err("用法: rr3-ctl diag --out <目录>（目录须不存在或为空）".into());
    };
    (flag == "--out" && !dir.is_empty() && !dir.starts_with('-'))
        .then(|| PathBuf::from(dir))
        .ok_or_else(|| format!("diag 只认 --out <非空目录>（收到：{}）", args.join(" ")))
}

fn rr3_diag_prep(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("建输出目录 {} 失败: {e}", dir.display()))?;
    let mut rd =
        std::fs::read_dir(dir).map_err(|e| format!("读输出目录 {} 失败: {e}", dir.display()))?;
    if rd.next().is_some() {
        return Err(format!("输出目录非空，拒绝覆盖诊断包: {}", dir.display()));
    }
    Ok(())
}

fn rr3_diag_query(bus: &str, cmd: &str, params: Value) -> Result<Value, String> {
    let env = rr3_ctl_query(bus, &format!("rr3.ctl.{cmd}"), &params)?;
    rr3_ctl_ensure(cmd, &env)?;
    Ok(env.get("result").cloned().unwrap_or(Value::Null))
}

fn rr3_diag_secret_key(k: &str) -> bool {
    let lower = k.to_ascii_lowercase();
    RR3_DIAG_SECRET_KEYS.iter().any(|w| lower.ends_with(w))
}

fn rr3_diag_mask_json(v: &Value) -> Value {
    if let Value::Object(map) = v {
        return Value::Object(
            map.iter()
                .map(|(k, val)| {
                    let masked = if rr3_diag_secret_key(k) {
                        Value::String("***".into())
                    } else {
                        rr3_diag_mask_json(val)
                    };
                    (k.clone(), masked)
                })
                .collect(),
        );
    }
    if let Value::Array(items) = v {
        return Value::Array(items.iter().map(rr3_diag_mask_json).collect());
    }
    if let Value::String(s) = v {
        return Value::String(rr_ipc::rr3_redact_secrets(s));
    }
    v.clone()
}

fn rr3_diag_units(dir: &Path) -> Value {
    let mut map = serde_json::Map::new();
    let mut names: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".log")
                .filter(|u| rr3_unit_name_ok(u))
                .map(|u| (u.to_string(), e.path()))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    for (unit, path) in names {
        let lines = rr3_tail_lines(&path, RR3_DIAG_UNIT_TAIL, RR3_DIAG_TAIL_BYTES)
            .unwrap_or_else(|e| vec![format!("读日志失败: {e}")]);
        map.insert(unit, json!(lines));
    }
    Value::Object(map)
}

/// 自检尾（S41-2d）：面板最近一次自检结果落盘于总线日志目录，缺失如实申报
fn rr3_diag_selftest(dir: &Path) -> Value {
    let path = dir.join("selftest.json");
    let res = rr_ipc::read::rr3_text_read(&path, 64 * 1024)
        .map_err(|e| format!("读自检尾失败: {e}"))
        .and_then(|text| {
            serde_json::from_str::<Value>(&text).map_err(|e| format!("自检尾解析失败: {e}"))
        });
    let v = match res {
        Ok(v) => v,
        Err(why) => return json!({ "available": false, "reason": why }),
    };
    rr3_diag_mask_json(&v)
}

/// 审计尾（S37/S41-2）：控制写操作与授权拒绝的最近 200 行，缺失如实申报
fn rr3_diag_audit(dir: &Path) -> Value {
    let path = dir.join("audit.jsonl");
    if !path.exists() {
        return json!({ "available": false, "lines": [] });
    }
    let lines = rr3_tail_lines(&path, 200, RR3_DIAG_TAIL_BYTES)
        .unwrap_or_else(|e| vec![format!("读审计尾失败: {e}")]);
    json!({ "available": true, "lines": lines })
}

fn rr3_diag_collect(bus: &str) -> Result<Vec<(&'static str, Value)>, String> {
    let mut out = Vec::new();
    for (file, cmd, tail) in RR3_DIAG_CTL {
        let v = rr3_diag_query(bus, cmd, json!({ "tail": tail }))?;
        out.push((file, rr3_diag_mask_json(&v)));
    }
    let dir = PathBuf::from(format!("{bus}.log"));
    out.push(("unit_logs.json", rr3_diag_units(&dir)));
    out.push(("selftest.json", rr3_diag_selftest(&dir)));
    out.push(("audit.json", rr3_diag_audit(&dir)));
    Ok(out)
}

fn rr3_diag_json(v: &Value) -> Vec<u8> {
    let mut out = serde_json::to_vec_pretty(v)
        .or_else(|e| serde_json::to_vec_pretty(&json!({ "error": e.to_string() })))
        .unwrap_or_else(|_| b"{\"error\":\"serialize failed\"}".to_vec());
    out.push(b'\n');
    out
}

fn rr3_diag_sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn rr3_diag_store(dir: &Path, name: &str, body: &[u8]) -> Result<Value, String> {
    let path = dir.join(name);
    let tmp = dir.join(format!(".{name}.tmp"));
    rr_ipc::persist::rr3_atomic_store(&path, &tmp, body)
        .map_err(|e| format!("写 {name} 失败: {e}"))?;
    Ok(json!({ "name": name, "bytes": body.len(), "sha256": rr3_diag_sha(body) }))
}

fn rr3_diag_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn rr3_diag_run(bus: &str, args: &[String]) -> Result<String, String> {
    let dir = rr3_diag_out(args)?;
    rr3_diag_prep(&dir)?;
    let files = rr3_diag_collect(bus)?;
    let comps = files
        .iter()
        .map(|(name, v)| rr3_diag_store(&dir, name, &rr3_diag_json(v)))
        .collect::<Result<Vec<_>, String>>()?;
    let man = json!({
        "schema_version": 1,
        "tool": "rr3-ctl",
        "version": rr_ipc::rr3_build_version(),
        "generated_unix": rr3_diag_now(),
        "files": comps,
    });
    rr3_diag_store(&dir, "manifest.json", &rr3_diag_json(&man))?;
    Ok(format!(
        "诊断包已导出到 {}（{} 个文件，manifest.json 记 sha256）",
        dir.display(),
        files.len() + 1
    ))
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn diag_units_read_redacted() {
        let dir = std::env::temp_dir().join(format!("rr3-diag-units-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rr3-act.log"), "a token=abc\nb\n").unwrap();
        std::fs::write(dir.join("other.log"), "ignore\n").unwrap();
        let v = rr3_diag_units(&dir);
        let act = v["rr3-act"].as_array().expect("rr3-act 行集");
        assert_eq!(act.len(), 2);
        assert!(act[0].as_str().unwrap().contains("token=***"));
        assert!(v.get("other").is_none(), "非 rr3-<小写> 文件不入包");
        let _ = std::fs::remove_dir_all(&dir);
        let empty = rr3_diag_units(&dir.join("absent"));
        assert!(empty.as_object().unwrap().is_empty());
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
        let lines = audit["lines"].as_array().unwrap();
        assert!(lines[0].as_str().unwrap().contains("读审计尾失败"));
        let _ = std::fs::remove_dir_all(&dir);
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
            for _ in 0..6 {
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
            serde_json::from_str(&std::fs::read_to_string(out.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(man["schema_version"], 1);
        assert_eq!(man["files"].as_array().unwrap().len(), 9);
        let logs = std::fs::read_to_string(out.join("logs.json")).unwrap();
        assert!(logs.contains("token=***") && !logs.contains("token=abc"));
        assert!(out.join("unit_logs.json").exists());
        let st: Value =
            serde_json::from_str(&std::fs::read_to_string(out.join("selftest.json")).unwrap())
                .unwrap();
        assert_eq!(st["available"], false, "无自检落盘如实申报缺失");
        let au: Value =
            serde_json::from_str(&std::fs::read_to_string(out.join("audit.json")).unwrap())
                .unwrap();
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
}
