// SPDX-License-Identifier: Apache-2.0
//! 产测记录校验：与 `prod/factory-tests.schema.json` 同源（S47-2）。

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::provision::{rr3_prov_all, Cal, Prov};
use crate::scan::{rr3_append_line, rr3_line_has, rr3_sn_ok};
use crate::station::{rr3_station_id_ok, RR3_SKUS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overall {
    Pass,
    Fail,
    Quarantine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Auto,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestItem {
    pub name: String,
    pub kind: Kind,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestRec {
    pub schema: String,
    pub sku: String,
    pub sn: String,
    pub station: String,
    pub test_limits_profile: String,
    pub started_unix: u64,
    pub finished_unix: u64,
    pub overall: Overall,
    pub items: Vec<TestItem>,
}

pub(crate) fn rr3_slug_ok(s: &str) -> bool {
    let b = s.as_bytes();
    let Some(&first) = b.first() else {
        return false;
    };
    matches!(first, b'a'..=b'z' | b'0'..=b'9')
        && (2..=48).contains(&b.len())
        && b[1..]
            .iter()
            .all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

fn rr3_code_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b.iter()
            .all(|c| matches!(c, b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
}

fn rr3_item_ok(it: &TestItem) -> bool {
    let op_shape = it
        .operator
        .as_ref()
        .is_none_or(|o| !o.is_empty() && o.chars().count() <= 32);
    let op_ok = op_shape & ((it.kind == Kind::Auto) | it.operator.is_some());
    let err_ok = it.error_code.as_ref().is_none_or(|e| rr3_code_ok(e));
    let name_ok = rr3_slug_ok(&it.name);
    let skip_ok = (it.verdict != Verdict::Skip)
        | (it.operator.as_ref().is_some_and(|o| !o.is_empty())
            & it.note.as_ref().is_some_and(|n| !n.is_empty()));
    let note_ok = it
        .note
        .as_ref()
        .is_none_or(|n| !n.is_empty() && n.chars().count() <= 128);
    let unit_ok = it.unit.as_ref().is_none_or(|u| u.chars().count() <= 16);
    [op_ok, err_ok, name_ok, skip_ok, note_ok, unit_ok]
        .into_iter()
        .all(|x| x)
}

fn rr3_test_ok(rec: &TestRec) -> bool {
    let items_ok = rec.items.iter().all(rr3_item_ok) & !rec.items.is_empty();
    let fail_ok =
        !((rec.overall == Overall::Pass) & rec.items.iter().any(|i| i.verdict == Verdict::Fail));
    [
        rec.schema == "rock3.factory-tests.v1",
        RR3_SKUS.contains(&rec.sku.as_str()),
        rr3_sn_ok(&rec.sn),
        rr3_station_id_ok(&rec.station),
        (1..=64).contains(&rec.test_limits_profile.chars().count()),
        rec.finished_unix >= rec.started_unix,
        items_ok,
        fail_ok,
    ]
    .into_iter()
    .all(|x| x)
}

fn rr3_test_check(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let Ok(text) = crate::args::rr3_read_text(file) else {
        return Err(rr3_err("io", format!("读取产测记录失败 {file}")));
    };
    let Ok(rec) = serde_json::from_str::<TestRec>(&text) else {
        return Err(rr3_err("config", "产测记录解析失败"));
    };
    if !rr3_test_ok(&rec) {
        return Err(rr3_err("config", "产测记录字段/约束非法"));
    }
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "test", "record": rec}).to_string()
    } else {
        format!("产测记录校验 PASS: sn={} items={}", rec.sn, rec.items.len())
    })
}

fn rr3_test_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let Ok(text) = crate::args::rr3_read_text(file) else {
        return Err(rr3_err("io", format!("读取产测记录失败 {file}")));
    };
    let Ok(rec) = serde_json::from_str::<TestRec>(&text) else {
        return Err(rr3_err("config", "产测记录解析失败"));
    };
    if !rr3_test_ok(&rec) {
        return Err(rr3_err("config", "产测记录字段/约束非法"));
    }
    let Ok(dup) = rr3_line_has(records, "sn", &rec.sn) else {
        return Err(rr3_err("config", "产测库读取失败"));
    };
    if dup {
        return Err(rr3_err("usage", "同一 SN 产测记录已存在"));
    }
    let Ok(line) = serde_json::to_string(&rec) else {
        return Err(rr3_err("config", "产测记录序列化失败"));
    };
    let Ok(()) = rr3_append_line(records, &line) else {
        return Err(rr3_err("io", "产测库写入失败"));
    };
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "test", "record": rec}).to_string()
    } else {
        format!("产测登记 PASS: sn={} items={}", rec.sn, rec.items.len())
    })
}

pub(crate) fn rr3_tests_load(path: &str) -> Result<Vec<TestRec>, Rr3Err> {
    let Ok(text) = crate::args::rr3_read_text(path) else {
        return Err(rr3_err("io", format!("读取产测库失败 {path}")));
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(rec) = serde_json::from_str::<TestRec>(line) else {
            return Err(rr3_err("config", format!("产测库第 {} 行解析失败", i + 1)));
        };
        if !rr3_test_ok(&rec) {
            return Err(rr3_err("config", "产测库记录约束非法"));
        }
        if !seen.insert(rec.sn.clone()) {
            return Err(rr3_err("config", "产测库存在重复 SN"));
        }
        out.push(rec);
    }
    let Some(()) = (!out.is_empty()).then_some(()) else {
        return Err(rr3_err("config", "产测库为空，无法统计良率"));
    };
    Ok(out)
}

fn rr3_pick_rms(c: &Cal) -> Option<f64> {
    c.mic_baseline.as_ref().map(|m| m.rms)
}

fn rr3_pick_floor(c: &Cal) -> Option<f64> {
    c.mic_baseline.as_ref().map(|m| m.noise_floor)
}

fn rr3_pick_scale(c: &Cal) -> Option<f64> {
    c.rail_adc.as_ref().and_then(|r| r.scale)
}

fn rr3_pick_offset(c: &Cal) -> Option<f64> {
    c.rail_adc.as_ref().and_then(|r| r.offset)
}

fn rr3_pick_oled(c: &Cal) -> Option<f64> {
    c.oled_contrast.map(f64::from)
}

type CalPick = fn(&Cal) -> Option<f64>;

const RR3_CAL_PICKS: [(&str, CalPick); 5] = [
    ("mic_rms", rr3_pick_rms),
    ("mic_floor", rr3_pick_floor),
    ("rail_scale", rr3_pick_scale),
    ("rail_offset", rr3_pick_offset),
    ("oled_contrast", rr3_pick_oled),
];

fn rr3_cal_stat(vals: &[f64]) -> Option<Value> {
    let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = ((max - min) * 1e6).round() / 1e6;
    (!vals.is_empty()).then(|| json!({"min": min, "max": max, "span": span}))
}

fn rr3_cal_dev(provs: &[Prov]) -> Map<String, Value> {
    let mut dev = Map::new();
    for (name, pick) in RR3_CAL_PICKS {
        let vals: Vec<f64> = provs.iter().filter_map(|p| pick(&p.calibration)).collect();
        if let Some(stat) = rr3_cal_stat(&vals) {
            dev.insert(name.to_string(), stat);
        }
    }
    dev
}

fn rr3_cal_report(provs: &[Prov]) -> Value {
    let mut versions: BTreeMap<String, u64> = BTreeMap::new();
    for p in provs {
        *versions.entry(p.calibration_version.clone()).or_insert(0) += 1;
    }
    json!({"versions": versions, "deviation": rr3_cal_dev(provs)})
}

fn rr3_yield_build(recs: &[TestRec], cal: Option<Value>) -> Value {
    let mut pass = 0u64;
    let mut fail = 0u64;
    let mut quar = 0u64;
    let mut pareto: BTreeMap<String, u64> = BTreeMap::new();
    for r in recs {
        pass += u64::from(r.overall == Overall::Pass);
        fail += u64::from(r.overall == Overall::Fail);
        quar += u64::from(r.overall == Overall::Quarantine);
        for it in &r.items {
            let hit = it
                .error_code
                .as_ref()
                .filter(|_| it.verdict == Verdict::Fail);
            if let Some(code) = hit {
                *pareto.entry(code.clone()).or_insert(0) += 1;
            }
        }
    }
    let total = recs.len() as u64;
    let mut pairs: Vec<(String, u64)> = pareto.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut doc = json!({
        "schema": "rock3.yield.v1",
        "total": total,
        "pass": pass,
        "fail": fail,
        "quarantine": quar,
        "fpy_bp": pass.saturating_mul(10000) / total,
        "pareto": pairs,
    });
    if let Some(cal) = cal {
        doc["calibration"] = cal;
    }
    doc
}

fn rr3_test_yield(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let recs = rr3_tests_load(records)?;
    let cal = rr3_req(rest, "--provisions")
        .map(rr3_prov_all)
        .transpose()?
        .as_deref()
        .map(rr3_cal_report);
    let doc = rr3_yield_build(&recs, cal);
    Ok(if rest.iter().any(|a| a == "--json") {
        doc.to_string()
    } else {
        format!(
            "良率统计 PASS: total={} pass={} fail={} quarantine={} fpy_bp={}",
            doc["total"], doc["pass"], doc["fail"], doc["quarantine"], doc["fpy_bp"]
        )
    })
}

/// `test check/add/yield`（S47-2/S48-4）
type TestCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_test_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, TestCmd); 3] = [
        ("check", rr3_test_check),
        ("add", rr3_test_add),
        ("yield", rr3_test_yield),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "test 仅支持 check/add/yield"));
    };
    run(&argv[2..])
}
