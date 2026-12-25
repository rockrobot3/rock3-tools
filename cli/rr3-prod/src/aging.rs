// SPDX-License-Identifier: Apache-2.0
//! 老化循环记录校验与登记：与 `prod/aging.schema.json` 同源（S47-5）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::factory::{rr3_slug_ok, Overall};
use crate::scan::{rr3_append_line, rr3_line_has, rr3_sn_ok};
use crate::station::{rr3_station_id_ok, RR3_SKUS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub name: String,
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub cycle: u64,
    pub ts: u64,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<Vec<Metric>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgingRec {
    pub schema: String,
    pub sku: String,
    pub sn: String,
    pub station: String,
    pub test_limits_profile: String,
    pub started_unix: u64,
    pub finished_unix: u64,
    pub cycles: u64,
    pub interval_s: u64,
    pub overall: Overall,
    pub samples: Vec<Sample>,
}

fn rr3_metric_ok(m: &Metric) -> bool {
    rr3_slug_ok(&m.name) & m.unit.as_ref().is_none_or(|u| u.chars().count() <= 16)
}

fn rr3_sample_ok(s: &Sample, cycles: u64, started: u64, finished: u64) -> bool {
    let op_ok = s
        .operator
        .as_ref()
        .is_none_or(|o| !o.is_empty() & (o.chars().count() <= 32));
    let note_ok = s
        .note
        .as_ref()
        .is_none_or(|n| !n.is_empty() & (n.chars().count() <= 128));
    let skip_ok = (s.verdict != Verdict::Skip) | (s.operator.is_some() & s.note.is_some());
    let time_ok = (s.ts >= started) & (s.ts <= finished);
    let metrics_ok = s
        .metrics
        .as_ref()
        .is_none_or(|ms| (ms.len() <= 8) & ms.iter().all(rr3_metric_ok));
    [
        s.cycle >= 1,
        s.cycle <= cycles,
        time_ok,
        op_ok,
        note_ok,
        skip_ok,
        metrics_ok,
    ]
    .into_iter()
    .all(|x| x)
}

fn rr3_aging_ok(rec: &AgingRec) -> bool {
    let samples_ok = rec
        .samples
        .iter()
        .all(|s| rr3_sample_ok(s, rec.cycles, rec.started_unix, rec.finished_unix));
    let fail_ok =
        !((rec.overall == Overall::Pass) & rec.samples.iter().any(|s| s.verdict == Verdict::Fail));
    [
        rec.schema == "rock3.aging.v1",
        RR3_SKUS.contains(&rec.sku.as_str()),
        rr3_sn_ok(&rec.sn),
        rr3_station_id_ok(&rec.station),
        (1..=64).contains(&rec.test_limits_profile.chars().count()),
        rec.finished_unix >= rec.started_unix,
        rec.cycles >= 1,
        rec.interval_s >= 1,
        !rec.samples.is_empty(),
        samples_ok,
        fail_ok,
    ]
    .into_iter()
    .all(|x| x)
}

fn rr3_aging_load(file: &str) -> Result<AgingRec, Rr3Err> {
    let text = crate::args::rr3_read_text(file)
        .map_err(|e| rr3_err("io", format!("读取老化记录失败 {file}: {e}")))?;
    let rec: AgingRec = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("老化记录解析失败: {e}")))?;
    if rr3_aging_ok(&rec) {
        Ok(rec)
    } else {
        Err(rr3_err("config", "老化记录字段/约束非法"))
    }
}

fn rr3_aging_check(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let rec = rr3_aging_load(file)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "aging", "record": rec}).to_string()
    } else {
        format!(
            "老化记录校验 PASS: sn={} cycles={} samples={}",
            rec.sn,
            rec.cycles,
            rec.samples.len()
        )
    })
}

fn rr3_aging_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let rec = rr3_aging_load(file)?;
    let _lk = crate::fleet::rr3_ledger_lock(records)?;
    let dup = rr3_line_has(records, "sn", &rec.sn)
        .map_err(|e| rr3_err("config", format!("老化库读取失败: {}", e.msg)))?;
    if dup {
        return Err(rr3_err(
            "usage",
            format!("同一 SN 老化记录已存在: {}", rec.sn),
        ));
    }
    let line = serde_json::to_string(&rec)
        .map_err(|e| rr3_err("config", format!("老化记录序列化失败: {e}")))?;
    rr3_append_line(records, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "aging", "record": rec}).to_string()
    } else {
        format!(
            "老化登记 PASS: sn={} cycles={} samples={}",
            rec.sn,
            rec.cycles,
            rec.samples.len()
        )
    })
}

fn rr3_aging_read(path: &str) -> Result<Vec<AgingRec>, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取老化库失败 {path}: {e}")))?;
    let parsed: Result<Vec<AgingRec>, Rr3Err> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| {
            serde_json::from_str::<AgingRec>(l)
                .map_err(|_| rr3_err("config", format!("老化库第 {} 行解析失败", i + 1)))
        })
        .collect();
    let recs = parsed?;
    let mut seen = std::collections::HashSet::new();
    if let Some(r) = recs.iter().find(|r| !seen.insert(r.sn.as_str())) {
        return Err(rr3_err(
            "config",
            format!("老化库存在重复 SN: {}（同 SN 只许一条）", r.sn),
        ));
    }
    let Some(bad) = recs.iter().position(|r| !rr3_aging_ok(r)) else {
        return (!recs.is_empty())
            .then_some(recs)
            .ok_or_else(|| rr3_err("config", "老化库为空，无法汇总"));
    };
    Err(rr3_err(
        "config",
        format!("老化库第 {} 行字段/约束非法", bad + 1),
    ))
}

fn rr3_aging_report(recs: &[AgingRec]) -> Value {
    let total = recs.len() as u64;
    let tally = |o: Overall| recs.iter().filter(|r| r.overall == o).count() as u64;
    let pass = tally(Overall::Pass);
    let fail = tally(Overall::Fail);
    let quar = tally(Overall::Quarantine);
    let cycles: u64 = recs.iter().fold(0u64, |a, r| a.saturating_add(r.cycles));
    let samples = recs.iter().flat_map(|r| r.samples.iter());
    let sample_fail = samples
        .clone()
        .filter(|s| s.verdict == Verdict::Fail)
        .count() as u64;
    let sample_skip = samples
        .clone()
        .filter(|s| s.verdict == Verdict::Skip)
        .count() as u64;
    let mut by_sku: BTreeMap<&str, u64> = BTreeMap::new();
    for r in recs {
        *by_sku.entry(r.sku.as_str()).or_insert(0) += 1;
    }
    json!({
        "schema": "rock3.aging-report.v1",
        "total": total,
        "pass": pass,
        "fail": fail,
        "quarantine": quar,
        "pass_bp": pass.saturating_mul(10000) / total,
        "cycles": cycles,
        "samples": samples.count() as u64,
        "sample_fail": sample_fail,
        "sample_skip": sample_skip,
        "by_sku": by_sku,
    })
}

fn rr3_aging_report_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let recs = rr3_aging_read(records)?;
    let doc = rr3_aging_report(&recs);
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "aging", "report": doc}).to_string()
    } else {
        format!(
            "老化汇总 PASS: total={} pass={} fail={} quarantine={} pass_bp={} cycles={} samples={} sample_fail={} sample_skip={}",
            doc["total"],
            doc["pass"],
            doc["fail"],
            doc["quarantine"],
            doc["pass_bp"],
            doc["cycles"],
            doc["samples"],
            doc["sample_fail"],
            doc["sample_skip"],
        )
    })
}

/// `aging check/add/report`（S47-5 老化循环与监控）
type AgingCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_aging_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, AgingCmd); 3] = [
        ("check", rr3_aging_check),
        ("add", rr3_aging_add),
        ("report", rr3_aging_report_cmd),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "aging 仅支持 check/add/report"));
    };
    run(&argv[2..])
}
