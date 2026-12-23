// SPDX-License-Identifier: Apache-2.0
//! 老化循环记录校验与登记：与 `prod/aging.schema.json` 同源（S47-5）。

use serde::{Deserialize, Serialize};
use serde_json::json;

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
        .is_none_or(|o| !o.is_empty() && o.chars().count() <= 32);
    let note_ok = s
        .note
        .as_ref()
        .is_none_or(|n| !n.is_empty() && n.chars().count() <= 128);
    let skip_ok = (s.verdict != Verdict::Skip) | (s.operator.is_some() & s.note.is_some());
    let time_ok = (s.ts >= started) & (s.ts <= finished);
    let metrics_ok = s
        .metrics
        .as_ref()
        .is_none_or(|ms| ms.len() <= 8 && ms.iter().all(rr3_metric_ok));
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
    let text = std::fs::read_to_string(file)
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

/// `aging check/add`（S47-5 老化循环与监控）
type AgingCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_aging_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, AgingCmd); 2] = [("check", rr3_aging_check), ("add", rr3_aging_add)];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "aging 仅支持 check/add"));
    };
    run(&argv[2..])
}
