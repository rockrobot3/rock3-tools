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

/// 输出目录准备：符号链接拒（不跟随、防诊断包落点越界）；已存在须为空目录，
/// 不存在则新建；诊断包是证据，不覆盖已有现场。
fn rr3_diag_prep(dir: &Path) -> Result<(), String> {
    let md = std::fs::symlink_metadata(dir).ok();
    if md.as_ref().is_some_and(|m| m.file_type().is_symlink()) {
        return Err(format!(
            "输出目录 {} 是符号链接（拒绝跟随，防诊断包落点越界）",
            dir.display()
        ));
    }
    if md.is_some_and(|m| !m.file_type().is_dir()) {
        return Err(format!("输出路径 {} 不是目录", dir.display()));
    }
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

/// 单元日志目录清点：目录不可读或任一条目读失败即点名返回 Err（不得折成空表
/// 冒充"无单元日志"——诊断包是现场证据，读不到与没有必须可区分）。
fn rr3_diag_unit_list(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut names: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map_err(|e| format!("读单元日志目录 {} 失败: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读单元日志目录 {} 条目失败: {e}", dir.display()))?
        .into_iter()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".log")
                .filter(|u| rr3_unit_name_ok(u))
                .map(|u| (u.to_string(), e.path()))
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(names)
}

/// per-unit 日志尾部聚合（与 selftest/audit 同口径：`available` + `reason` + 体）。
fn rr3_diag_units(dir: &Path) -> Value {
    let names = match rr3_diag_unit_list(dir) {
        Ok(names) => names,
        Err(why) => return json!({ "available": false, "reason": why, "units": {} }),
    };
    let units = names
        .into_iter()
        .map(|(unit, path)| {
            let lines = rr3_tail_lines(&path, RR3_DIAG_UNIT_TAIL, RR3_DIAG_TAIL_BYTES)
                .unwrap_or_else(|e| vec![format!("读日志失败: {e}")]);
            (unit, json!(lines))
        })
        .collect::<serde_json::Map<String, Value>>();
    json!({ "available": true, "units": Value::Object(units) })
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

/// 审计尾（S37/S41-2）：控制写操作与授权拒绝的最近 200 行；缺失/非普通文件/读失败
/// 统一 `available:false` 并点名原因（与面板 `/api/audit` 同口径），不把错误冒充成行。
fn rr3_diag_audit(dir: &Path) -> Value {
    let path = dir.join("audit.jsonl");
    match rr3_tail_lines(&path, 200, RR3_DIAG_TAIL_BYTES) {
        Ok(lines) => json!({ "available": true, "lines": lines }),
        Err(e) => json!({
            "available": false,
            "reason": format!("读审计尾失败: {e}"),
            "lines": [],
        }),
    }
}

fn rr3_diag_flow(bus: &str) -> Value {
    let env = match rr3_ctl_query(bus, "rr3.ctl.flow.list", &json!({})) {
        Ok(v) => v,
        Err(e) => return json!({ "available": false, "reason": e }),
    };
    if let Err(msg) = rr3_ctl_ensure("flow", &env) {
        return json!({ "available": false, "reason": msg });
    }
    rr3_diag_mask_json(&env.get("result").cloned().unwrap_or(Value::Null))
}

fn rr3_diag_collect(bus: &str) -> Result<Vec<(&'static str, Value)>, String> {
    let mut out = Vec::new();
    for (file, cmd, tail) in RR3_DIAG_CTL {
        let v = rr3_diag_query(bus, cmd, json!({ "tail": tail }))?;
        out.push((file, rr3_diag_mask_json(&v)));
    }
    let dir = PathBuf::from(format!("{bus}.log"));
    out.push(("flows.json", rr3_diag_flow(bus)));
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

/// 临时名 pid+序号唯一（S49-431）：固定 `.{name}.tmp` 在并发导出共用中间态时会把
/// 撕裂文本提成证据件（manifest 记己方摘要，与文件不符），残留目录也会卡死导出；
/// 与 persist/boot/prov 同纪律。
fn rr3_diag_tmp(dir: &Path, name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{name}.{}.{n}.tmp", std::process::id()))
}

fn rr3_diag_store(dir: &Path, name: &str, body: &[u8]) -> Result<Value, String> {
    let path = dir.join(name);
    let tmp = rr3_diag_tmp(dir, name);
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
mod tests;
