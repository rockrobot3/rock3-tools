// SPDX-License-Identifier: Apache-2.0
//! 返修记录校验：与 `prod/rma.schema.json` 同源，强类型解析后复核约束。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, Rr3Err};
use crate::scan::rr3_sn_ok;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RmaReason {
    Doa,
    NoBoot,
    PeriphFault,
    Calibration,
    Other,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RmaStatus {
    Open,
    Diagnosing,
    Rework,
    Replaced,
    Closed,
    Scrapped,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RmaAction {
    Received,
    Diagnosed,
    Reworked,
    Swapped,
    Tested,
    Closed,
    Scrapped,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RmaResult {
    Pass,
    Fail,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RmaSwap {
    pub old_sn: String,
    pub new_sn: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RmaHist {
    pub ts: u64,
    pub action: RmaAction,
    pub operator: String,
    pub result: RmaResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RmaRec {
    pub schema: String,
    pub rma_id: String,
    pub sn: String,
    pub reason: RmaReason,
    pub status: RmaStatus,
    pub received_unix: u64,
    pub updated_unix: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_unix: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fault_codes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap: Option<RmaSwap>,
    pub history: Vec<RmaHist>,
}

fn rr3_id_ok(v: &str) -> bool {
    (4..=32).contains(&v.len())
        && v.bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'0'..=b'9' | b'-'))
}

fn rr3_code_ok(v: &str) -> bool {
    (1..=32).contains(&v.len())
        && v.bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
}

fn rr3_hist_ok(h: &RmaHist) -> bool {
    !h.operator.is_empty()
        && h.operator.chars().count() <= 32
        && h.note.as_ref().is_none_or(|n| n.chars().count() <= 128)
}

fn rr3_rma_sub(r: &RmaRec) -> bool {
    r.swap
        .as_ref()
        .is_none_or(|s| s.old_sn != s.new_sn && rr3_sn_ok(&s.old_sn) && rr3_sn_ok(&s.new_sn))
        && r.fault_codes.iter().all(|c| rr3_code_ok(c))
        && !r.history.is_empty()
        && r.history.iter().all(rr3_hist_ok)
}

fn rr3_rma_ok(r: &RmaRec) -> bool {
    r.schema == "rock3.rma.v1"
        && rr3_id_ok(&r.rma_id)
        && rr3_sn_ok(&r.sn)
        && r.received_unix <= r.updated_unix
        && r.closed_unix.is_none_or(|c| c >= r.updated_unix)
        && rr3_rma_sub(r)
}

/// `rma check --file <rma.json> [--json]`（S48-3 返修记录校验）
pub fn rr3_rma_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("check") {
        return Err(rr3_err("usage", "rma 仅支持 check"));
    }
    let rest = &argv[2..];
    let Some(file) = crate::args::rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let text = std::fs::read_to_string(file)
        .map_err(|e| rr3_err("io", format!("读取 RMA 记录失败 {file}: {e}")))?;
    let rec: RmaRec = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("RMA 记录解析失败: {e}")))?;
    if !rr3_rma_ok(&rec) {
        return Err(rr3_err("config", "RMA 记录字段/约束非法"));
    }
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!(
            "RMA 校验 PASS: id={} sn={} history={}",
            rec.rma_id,
            rec.sn,
            rec.history.len()
        )
    })
}
