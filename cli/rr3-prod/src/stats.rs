// SPDX-License-Identifier: Apache-2.0
//! 扫码流水统计：按动作/工位/SKU 汇总事件数与时间跨度（S48-4）。

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::scan::rr3_sn_ok;
use crate::station::{rr3_station_id_ok, RR3_ACTIONS, RR3_CHANNELS, RR3_SKUS};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScanEvent {
    ts: u64,
    station: String,
    sku: String,
    channel: String,
    sn: String,
    action: String,
    result: String,
}

fn rr3_ev_bad(ev: &ScanEvent) -> Option<&'static str> {
    let checks: [(&'static str, bool); 6] = [
        ("result", ev.result == "accepted"),
        ("sn", rr3_sn_ok(&ev.sn)),
        ("station", rr3_station_id_ok(&ev.station)),
        ("sku", RR3_SKUS.contains(&ev.sku.as_str())),
        ("channel", RR3_CHANNELS.contains(&ev.channel.as_str())),
        ("action", RR3_ACTIONS.contains(&ev.action.as_str())),
    ];
    checks.iter().find(|(_, ok)| !ok).map(|(name, _)| *name)
}

fn rr3_stats_load(path: &str) -> Result<Vec<ScanEvent>, Rr3Err> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| rr3_err("io", format!("读取扫码流水失败 {path}: {e}")))?;
    let mut out = Vec::new();
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(ev) = serde_json::from_str::<ScanEvent>(line) else {
            return Err(rr3_err(
                "config",
                format!("扫码流水第 {} 行解析失败", i + 1),
            ));
        };
        if let Some(field) = rr3_ev_bad(&ev) {
            return Err(rr3_err(
                "config",
                format!("扫码流水第 {} 行字段非法: {field}", i + 1),
            ));
        }
        out.push(ev);
    }
    if out.is_empty() {
        return Err(rr3_err("config", "扫码流水为空，无法统计"));
    }
    Ok(out)
}

fn rr3_stats_build(evs: &[ScanEvent]) -> Value {
    let mut by_action = BTreeMap::new();
    let mut by_station = BTreeMap::new();
    let mut by_sku = BTreeMap::new();
    let mut st_span: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for ev in evs {
        *by_action.entry(ev.action.clone()).or_insert(0u64) += 1;
        *by_station.entry(ev.station.clone()).or_insert(0u64) += 1;
        *by_sku.entry(ev.sku.clone()).or_insert(0u64) += 1;
        let e = st_span.entry(ev.station.clone()).or_insert((ev.ts, ev.ts));
        e.0 = e.0.min(ev.ts);
        e.1 = e.1.max(ev.ts);
    }
    let station_span: BTreeMap<String, u64> = st_span
        .into_iter()
        .map(|(k, (a, b))| (k, b.saturating_sub(a)))
        .collect();
    let first = evs.iter().map(|e| e.ts).min().unwrap_or(0);
    let last = evs.iter().map(|e| e.ts).max().unwrap_or(0);
    json!({
        "schema": "rock3.scan-stats.v1",
        "total": evs.len(),
        "first_unix": first,
        "last_unix": last,
        "span_s": last.saturating_sub(first),
        "by_action": by_action,
        "by_station": by_station,
        "by_station_span_s": station_span,
        "by_sku": by_sku,
    })
}

/// `stats --ledger <scan.jsonl> [--json]`（S48-4 产能/节拍汇总）
pub fn rr3_stats_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(ledger) = rr3_req(rest, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let evs = rr3_stats_load(ledger)?;
    let doc = rr3_stats_build(&evs);
    Ok(if rest.iter().any(|a| a == "--json") {
        doc.to_string()
    } else {
        format!(
            "产能统计 PASS: total={} span_s={} first={} last={}",
            doc["total"], doc["span_s"], doc["first_unix"], doc["last_unix"]
        )
    })
}
