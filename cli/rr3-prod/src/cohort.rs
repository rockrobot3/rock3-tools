// SPDX-License-Identifier: Apache-2.0
//! 分阶段升级 cohort 筛选（S48-2）：车队清单 → `prod/cohort.schema.json` 计划。

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::scan::rr3_sn_ok;
use crate::station::{RR3_CHANNELS, RR3_SKUS};
use crate::unit::{rr3_hw_ok, rr3_len_ok, rr3_ver_ok, RR3_STATUS};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FleetEntry {
    pub sn: String,
    pub sku: String,
    pub hw_rev: String,
    pub firmware_version: String,
    pub channel: String,
    pub status: String,
    pub last_seen_unix: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_order: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FleetDoc {
    schema: String,
    #[serde(rename = "generated_unix")]
    _generated_unix: u64,
    entries: Vec<FleetEntry>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sku: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

fn rr3_entry_ok(e: &FleetEntry) -> bool {
    let enums = [
        ("sku", e.sku.as_str(), &RR3_SKUS[..]),
        ("channel", e.channel.as_str(), &RR3_CHANNELS[..]),
        ("status", e.status.as_str(), &RR3_STATUS[..]),
    ];
    if !enums
        .iter()
        .all(|(_, value, allowed)| allowed.contains(value))
    {
        return false;
    }
    if !rr3_hw_ok(&e.hw_rev) || !rr3_ver_ok(&e.firmware_version) || !rr3_sn_ok(&e.sn) {
        return false;
    }
    let batch_ok = e.batch.as_deref().is_none_or(rr3_len_ok);
    let work_ok = e.work_order.as_deref().is_none_or(rr3_len_ok);
    batch_ok && work_ok
}

fn rr3_fleet_check(doc: &FleetDoc) -> Result<(), Rr3Err> {
    if doc.schema != "rock3.fleet.v1" {
        return Err(rr3_err(
            "config",
            format!("车队 schema 不符: {}", doc.schema),
        ));
    }
    if doc.entries.is_empty() {
        return Err(rr3_err("config", "车队清单 entries 为空"));
    }
    let mut seen = HashSet::new();
    for e in &doc.entries {
        if !rr3_entry_ok(e) || !seen.insert(e.sn.as_str()) {
            return Err(rr3_err(
                "config",
                format!("车队设备非法或 SN 重复: {}", e.sn),
            ));
        }
    }
    Ok(())
}

fn rr3_fleet_load(path: &str) -> Result<FleetDoc, Rr3Err> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| rr3_err("io", format!("读取车队清单失败 {path}: {e}")))?;
    let doc: FleetDoc = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("车队清单 JSON 解析失败: {e}")))?;
    rr3_fleet_check(&doc)?;
    Ok(doc)
}

fn rr3_sel_any(sel: &Selector) -> bool {
    [
        sel.batch.is_some(),
        sel.sku.is_some(),
        sel.channel.is_some(),
        sel.status.is_some(),
        sel.limit.is_some(),
    ]
    .iter()
    .any(|v| *v)
}

fn rr3_sel_ok(sel: &Selector) -> bool {
    let sku_ok = sel.sku.as_deref().is_none_or(|v| RR3_SKUS.contains(&v));
    let chan_ok = sel
        .channel
        .as_deref()
        .is_none_or(|v| RR3_CHANNELS.contains(&v));
    let stat_ok = sel
        .status
        .as_deref()
        .is_none_or(|v| RR3_STATUS.contains(&v));
    let batch_ok = sel.batch.as_deref().is_none_or(rr3_len_ok);
    sku_ok & chan_ok & stat_ok & batch_ok
}

fn rr3_sel_parse(argv: &[String]) -> Result<Selector, Rr3Err> {
    let batch = rr3_req(argv, "--batch").map(str::to_string);
    let sku = rr3_req(argv, "--sku").map(str::to_string);
    let channel = rr3_req(argv, "--channel").map(str::to_string);
    let status = rr3_req(argv, "--status").map(str::to_string);
    let limit = rr3_req(argv, "--limit")
        .map(|s| {
            s.parse::<usize>()
                .map_err(|e| rr3_err("usage", format!("--limit 非法: {e}")))
        })
        .transpose()?;
    let sel = Selector {
        batch,
        sku,
        channel,
        status,
        limit,
    };
    if sel.limit == Some(0) || !rr3_sel_any(&sel) {
        return Err(rr3_err("usage", "至少指定一个筛选条件或 --limit（>0）"));
    }
    if !rr3_sel_ok(&sel) {
        return Err(rr3_err("usage", "筛选条件的 SKU/渠道/状态/批次非法"));
    }
    Ok(sel)
}

fn rr3_sel_match(e: &FleetEntry, s: &Selector) -> bool {
    let batch_ok = s
        .batch
        .as_deref()
        .is_none_or(|b| e.batch.as_deref() == Some(b));
    let sku_ok = s.sku.as_deref().is_none_or(|v| e.sku.as_str() == v);
    let chan_ok = s.channel.as_deref().is_none_or(|v| e.channel.as_str() == v);
    let stat_ok = s.status.as_deref().is_none_or(|v| e.status.as_str() == v);
    batch_ok && sku_ok && chan_ok && stat_ok
}

fn rr3_cohort_select(doc: &FleetDoc, sel: &Selector) -> Result<Vec<FleetEntry>, Rr3Err> {
    let mut out: Vec<FleetEntry> = doc
        .entries
        .iter()
        .filter(|e| rr3_sel_match(e, sel))
        .cloned()
        .collect();
    out.sort_by(|a, b| a.sn.cmp(&b.sn));
    if let Some(limit) = sel.limit {
        out.truncate(limit);
    }
    if out.is_empty() {
        return Err(rr3_err("config", "筛选条件无匹配设备"));
    }
    Ok(out)
}

fn rr3_cohort_build(sel: &Selector, entries: &[FleetEntry]) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    json!({
        "schema": "rock3.cohort.v1", "generated_unix": now,
        "selector": sel, "total": entries.len(), "devices": entries,
    })
    .to_string()
}

/// `cohort select --fleet <json> --out <json> [筛选条件...] [--json]`
pub fn rr3_cohort_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("select") {
        return Err(rr3_err("usage", "cohort 仅支持 select"));
    }
    let rest = &argv[2..];
    let Some(fleet) = rr3_req(rest, "--fleet") else {
        return Err(rr3_err("usage", "缺少 --fleet"));
    };
    let Some(out) = rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let sel = rr3_sel_parse(rest)?;
    let doc = rr3_fleet_load(fleet)?;
    let entries = rr3_cohort_select(&doc, &sel)?;
    let text = rr3_cohort_build(&sel, &entries);
    crate::fleet::rr3_write_atomic(out, &text)?;
    let sel_json = serde_json::to_string(&sel).unwrap_or_default();
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "cohort", "out": out, "total": entries.len()}).to_string()
    } else {
        format!(
            "cohort PASS: out={out} total={} selector={sel_json}",
            entries.len()
        )
    })
}
