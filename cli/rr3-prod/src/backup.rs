// SPDX-License-Identifier: Apache-2.0
//! 记录备份与恢复：JSONL 台账封装为带计数的备份文档并原子恢复（S48-6）。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::args::{rr3_err, rr3_req, Rr3Err};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupDoc {
    schema: String,
    line_count: usize,
    lines: Vec<String>,
}

fn rr3_line_ok(l: &str) -> bool {
    !l.contains(['\n', '\r'])
        & !l.trim().is_empty()
        & serde_json::from_str::<Value>(l).is_ok_and(|v| v.is_object())
}

fn rr3_lines_load(path: &str) -> Result<Vec<String>, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取记录失败 {path}: {e}")))?;
    let lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    if lines.is_empty() || !lines.iter().all(|l| rr3_line_ok(l)) {
        return Err(rr3_err("config", "记录为空或含非 JSON 对象行"));
    }
    Ok(lines)
}

fn rr3_bak_doc(text: &str) -> Result<BackupDoc, Rr3Err> {
    let doc: BackupDoc = serde_json::from_str(text)
        .map_err(|e| rr3_err("config", format!("备份文档解析失败: {e}")))?;
    let lines_ok = doc.lines.iter().all(|l| rr3_line_ok(l));
    let ok = [
        doc.schema == "rock3.backup.v1",
        doc.line_count == doc.lines.len(),
        !doc.lines.is_empty(),
        lines_ok,
    ]
    .into_iter()
    .all(|x| x);
    if !ok {
        return Err(rr3_err("config", "备份文档头/行数/记录行非法"));
    }
    Ok(doc)
}

/// `backup --source <ledger.jsonl> --out <backup.json> [--json]`
pub fn rr3_backup_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(source) = rr3_req(rest, "--source") else {
        return Err(rr3_err("usage", "缺少 --source"));
    };
    let Some(out) = rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let _lk = crate::fleet::rr3_ledger_lock(source)?;
    let lines = rr3_lines_load(source)?;
    let doc = json!({
        "schema": "rock3.backup.v1",
        "line_count": lines.len(),
        "lines": lines,
    });
    let body = serde_json::to_string_pretty(&doc)
        .map_err(|e| rr3_err("config", format!("备份序列化失败: {e}")))?;
    crate::fleet::rr3_write_atomic(out, &body)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "backup", "line_count": lines.len()}).to_string()
    } else {
        format!("记录备份 PASS: lines={} out={out}", lines.len())
    })
}

/// `restore --backup <backup.json> --out <ledger.jsonl> [--json]`
pub fn rr3_restore_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(backup) = rr3_req(rest, "--backup") else {
        return Err(rr3_err("usage", "缺少 --backup"));
    };
    let Some(out) = rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let text = crate::args::rr3_read_text(backup)
        .map_err(|e| rr3_err("io", format!("读取备份失败 {backup}: {e}")))?;
    let doc = rr3_bak_doc(&text)?;
    let body = format!("{}\n", doc.lines.join("\n"));
    let n = body.lines().filter(|l| !l.trim().is_empty()).count();
    if n != doc.line_count {
        return Err(rr3_err("config", "恢复行数与备份计数不一致，拒绝覆盖目标"));
    }
    let _lk = crate::fleet::rr3_ledger_lock(out)?;
    crate::fleet::rr3_write_atomic(out, &body)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "restore", "line_count": n}).to_string()
    } else {
        format!("记录恢复 PASS: lines={} out={out}", n)
    })
}
