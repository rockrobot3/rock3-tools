// SPDX-License-Identifier: Apache-2.0
//! 产测记录校验：与 `prod/factory-tests.schema.json` 同源（S47-2）。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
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

fn rr3_slug_ok(s: &str) -> bool {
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
    let op_ok = it.kind == Kind::Auto
        || it
            .operator
            .as_ref()
            .is_some_and(|o| !o.is_empty() && o.chars().count() <= 32);
    let err_ok = it.error_code.as_ref().is_none_or(|e| rr3_code_ok(e));
    let name_ok = rr3_slug_ok(&it.name);
    [op_ok, err_ok, name_ok].into_iter().all(|x| x)
}

fn rr3_test_ok(rec: &TestRec) -> bool {
    let items_ok = !rec.items.is_empty() && rec.items.iter().all(rr3_item_ok);
    let fail_ok =
        !(rec.overall == Overall::Pass && rec.items.iter().any(|i| i.verdict == Verdict::Fail));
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
    let Ok(text) = std::fs::read_to_string(file) else {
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
        format!(
            "产测记录校验 PASS: sn={} overall={:?} items={}",
            rec.sn,
            rec.overall,
            rec.items.len()
        )
    })
}

fn rr3_test_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let Ok(text) = std::fs::read_to_string(file) else {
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
        format!(
            "产测登记 PASS: sn={} overall={:?} items={}",
            rec.sn,
            rec.overall,
            rec.items.len()
        )
    })
}

/// `test check --file <factory-test.json> [--json]` / `test add ...`（S47-2）
type TestCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_test_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, TestCmd); 2] = [("check", rr3_test_check), ("add", rr3_test_add)];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "test 仅支持 check/add"));
    };
    run(&argv[2..])
}
