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

fn rr3_stats_ev(line: &str, n: usize) -> Result<ScanEvent, Rr3Err> {
    let ev: ScanEvent = serde_json::from_str(line)
        .map_err(|_| rr3_err("config", format!("扫码流水第 {n} 行解析失败")))?;
    rr3_ev_bad(&ev).map_or(Ok(ev), |f| {
        Err(rr3_err("config", format!("扫码流水第 {n} 行字段非法: {f}")))
    })
}

fn rr3_stats_load(path: &str) -> Result<Vec<ScanEvent>, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取扫码流水失败 {path}: {e}")))?;
    let out: Vec<ScanEvent> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| rr3_stats_ev(line, i + 1))
        .collect::<Result<Vec<_>, _>>()?;
    if out.is_empty() {
        return Err(rr3_err("config", "扫码流水为空，无法统计"));
    }
    Ok(out)
}

fn rr3_stats_target(rest: &[String]) -> Result<Option<u64>, Rr3Err> {
    let raw = rr3_req(rest, "--target-per-hour");
    let parsed = raw
        .map(|s| {
            s.parse::<u64>()
                .map_err(|e| rr3_err("usage", format!("--target-per-hour 非法: {e}")))
        })
        .transpose()?;
    let bad = parsed == Some(0);
    (!bad)
        .then_some(parsed)
        .ok_or_else(|| rr3_err("usage", "--target-per-hour 须为正整数"))
}

fn rr3_cap_build(span_s: u64, total: u64, target: Option<u64>) -> Result<Option<Value>, Rr3Err> {
    let Some(n) = target else {
        return Ok(None);
    };
    let cycle_ms = span_s.saturating_mul(1000) / total;
    let bad = cycle_ms == 0;
    let num = u128::from(n)
        .saturating_mul(u128::from(span_s))
        .saturating_mul(1000);
    let den = u128::from(total) * 3_600_000;
    let need = num.div_ceil(den).clamp(1, u128::from(u64::MAX)) as u64;
    let cap = json!({
        "target_per_hour": n,
        "cycle_ms": cycle_ms,
        "stations_needed": need,
    });
    (!bad)
        .then_some(Some(cap))
        .ok_or_else(|| rr3_err("config", "流水时间跨度为 0，无法推算产能"))
}

fn rr3_stats_build(evs: &[ScanEvent], target: Option<u64>) -> Result<Value, Rr3Err> {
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
    let span_s = last.saturating_sub(first);
    let cap = rr3_cap_build(span_s, evs.len() as u64, target)?;
    let mut doc = json!({
        "schema": "rock3.scan-stats.v1",
        "total": evs.len(),
        "first_unix": first,
        "last_unix": last,
        "span_s": span_s,
        "by_action": by_action,
        "by_station": by_station,
        "by_station_span_s": station_span,
        "by_sku": by_sku,
    });
    let _ = doc
        .as_object_mut()
        .and_then(|o| cap.map(|c| o.insert("capacity".into(), c)));
    Ok(doc)
}

/// `stats --ledger <scan.jsonl> [--target-per-hour <N>] [--json]`（S48-4 产能/节拍汇总）
pub fn rr3_stats_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(ledger) = rr3_req(rest, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let target = rr3_stats_target(rest)?;
    let _lk = crate::fleet::rr3_ledger_lock(ledger)?;
    let evs = rr3_stats_load(ledger)?;
    let doc = rr3_stats_build(&evs, target)?;
    let cap_note = doc
        .get("capacity")
        .map(|c| {
            format!(
                " target={} cycle_ms={} stations_needed={}",
                c["target_per_hour"], c["cycle_ms"], c["stations_needed"]
            )
        })
        .unwrap_or_default();
    Ok(if rest.iter().any(|a| a == "--json") {
        doc.to_string()
    } else {
        format!(
            "产能统计 PASS: total={} span_s={} first={} last={}{cap_note}",
            doc["total"], doc["span_s"], doc["first_unix"], doc["last_unix"]
        )
    })
}
