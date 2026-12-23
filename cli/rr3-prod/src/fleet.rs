// SPDX-License-Identifier: Apache-2.0
//! 车队清单导出（S48-1）：履历库 JSONL → `prod/fleet.schema.json` 清单。

use std::collections::HashSet;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::args::{rr3_err, Rr3Err};
use crate::unit::{self, UnitRec};

static RR3_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn rr3_write_atomic(path: &str, doc: &str) -> Result<(), Rr3Err> {
    let p = std::path::Path::new(path);
    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| rr3_err("io", format!("创建清单目录失败 {path}: {e}")))?;
    }
    let seq = RR3_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = format!("{path}.{}.{seq}.tmp", std::process::id());
    let res = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(doc.as_bytes()).and_then(|_| f.sync_all()))
        .and_then(|_| std::fs::rename(&tmp, path));
    res.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        rr3_err("io", format!("原子写入失败 {path}: {e}"))
    })
}

fn rr3_fleet_entries(text: &str) -> Result<Vec<UnitRec>, Rr3Err> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let rec = unit::rr3_unit_parse(line)?;
        if !seen.insert(rec.sn.clone()) {
            return Err(rr3_err("config", format!("履历库 SN 重复: {}", rec.sn)));
        }
        out.push(rec);
    }
    if out.is_empty() {
        return Err(rr3_err("config", "履历库为空，无法导出车队清单"));
    }
    out.sort_by(|a, b| a.sn.cmp(&b.sn));
    Ok(out)
}

fn rr3_fleet_build(records: &[UnitRec]) -> String {
    let entries: Vec<Value> = records
        .iter()
        .map(|r| {
            json!({
                "sn": &r.sn, "sku": &r.sku, "hw_rev": &r.hw_rev,
                "firmware_version": &r.firmware_version, "channel": &r.channel,
                "status": &r.status, "last_seen_unix": r.updated_unix,
                "batch": &r.batch, "work_order": &r.work_order,
            })
        })
        .collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    json!({
        "schema": "rock3.fleet.v1", "generated_unix": now, "entries": entries,
    })
    .to_string()
}

fn rr3_fleet_export(records_path: &str, out_path: &str) -> Result<String, Rr3Err> {
    let text = std::fs::read_to_string(records_path)
        .map_err(|e| rr3_err("io", format!("读取履历库失败 {records_path}: {e}")))?;
    let recs = rr3_fleet_entries(&text)?;
    let doc = rr3_fleet_build(&recs);
    rr3_write_atomic(out_path, &doc)?;
    Ok(doc)
}

/// `fleet export --records <jsonl> --out <json> [--json]`
pub fn rr3_fleet_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("export") {
        return Err(rr3_err("usage", "fleet 仅支持 export"));
    }
    let rest = &argv[2..];
    let Some(records) = crate::args::rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(out) = crate::args::rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let doc = rr3_fleet_export(records, out)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "fleet", "out": out, "bytes": doc.len()}).to_string()
    } else {
        format!("车队清单 PASS: out={out} bytes={}", doc.len())
    })
}
