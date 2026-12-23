// SPDX-License-Identifier: Apache-2.0
//! 返修记录领域模型：与 `prod/rma.schema.json` 同源，强类型解析、约束复核与状态流转。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, Rr3Err};
use crate::scan::{rr3_code_ok, rr3_sn_ok};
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

pub(crate) fn rr3_id_ok(v: &str) -> bool {
    (4..=32).contains(&v.len())
        && v.bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'0'..=b'9' | b'-'))
}

fn rr3_hist_ok(h: &RmaHist) -> bool {
    !h.operator.is_empty()
        & (h.operator.chars().count() <= 32)
        & h.note.as_ref().is_none_or(|n| n.chars().count() <= 128)
}

fn rr3_rma_sub(r: &RmaRec) -> bool {
    r.swap
        .as_ref()
        .is_none_or(|s| s.old_sn != s.new_sn && rr3_sn_ok(&s.old_sn) && rr3_sn_ok(&s.new_sn))
        & r.fault_codes.iter().all(|c| rr3_code_ok(c))
        & (r.fault_codes.len() <= 16)
        & !r.history.is_empty()
        & r.history.iter().all(rr3_hist_ok)
}

pub(crate) fn rr3_rma_ok(r: &RmaRec) -> bool {
    r.schema == "rock3.rma.v1"
        && rr3_id_ok(&r.rma_id)
        && rr3_sn_ok(&r.sn)
        && r.received_unix <= r.updated_unix
        && r.closed_unix.is_none_or(|c| c >= r.updated_unix)
        && rr3_rma_sub(r)
}

fn rr3_rma_line(line: &str, no: usize) -> Result<RmaRec, Rr3Err> {
    serde_json::from_str::<RmaRec>(line)
        .map_err(|e| rr3_err("config", format!("返修库第 {no} 行解析失败: {e}")))
}

pub(crate) fn rr3_rma_read(path: &str) -> Result<Vec<RmaRec>, Rr3Err> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Err(rr3_err("io", format!("读取返修库失败 {path}")));
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let rec = rr3_rma_line(line, i + 1)?;
        if !rr3_rma_ok(&rec) {
            return Err(rr3_err("config", "返修库记录约束非法"));
        }
        if !seen.insert(rec.rma_id.clone()) {
            return Err(rr3_err("config", "返修库存在重复单号"));
        }
        out.push(rec);
    }
    Ok(out)
}

pub(crate) fn rr3_rma_find(path: &str, id: &str) -> Result<RmaRec, Rr3Err> {
    let recs = rr3_rma_read(path)?;
    let Some(rec) = recs.into_iter().find(|r| r.rma_id == id) else {
        return Err(rr3_err("config", format!("返修库未找到单号 {id}")));
    };
    Ok(rec)
}

pub(crate) fn rr3_rma_save(path: &str, recs: &[RmaRec]) -> Result<(), Rr3Err> {
    let Ok(rows) = recs
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()
    else {
        return Err(rr3_err("config", "返修库序列化失败"));
    };
    crate::fleet::rr3_write_atomic(path, &format!("{}\n", rows.join("\n")))
}

pub(crate) fn rr3_rma_mut(rec: &mut RmaRec, op: &str, status_s: &str) -> Result<(), Rr3Err> {
    let Ok(st) = serde_json::from_value::<RmaStatus>(json!(status_s)) else {
        return Err(rr3_err("usage", format!("未知返修状态: {status_s}")));
    };
    if !matches!(st, RmaStatus::Closed | RmaStatus::Scrapped) {
        return Err(rr3_err("usage", "关闭状态仅支持 closed/scrapped"));
    }
    if matches!(rec.status, RmaStatus::Closed | RmaStatus::Scrapped) {
        return Err(rr3_err("usage", "返修单已关闭，不得重复关闭"));
    }
    let Ok(dur) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return Err(rr3_err("io", "系统时间早于 UNIX 纪元"));
    };
    let ts = dur.as_secs();
    let action = if matches!(st, RmaStatus::Closed) {
        RmaAction::Closed
    } else {
        RmaAction::Scrapped
    };
    rec.status = st;
    rec.updated_unix = ts;
    rec.closed_unix = Some(ts);
    rec.history.push(RmaHist {
        ts,
        action,
        operator: op.into(),
        result: RmaResult::Pass,
        note: None,
    });
    if !rr3_rma_ok(rec) {
        return Err(rr3_err("usage", "关闭后返修记录约束非法"));
    }
    Ok(())
}

pub(crate) fn rr3_rma_fault(rec: &mut RmaRec, code: &str, op: &str) -> Result<(), Rr3Err> {
    let closed = matches!(rec.status, RmaStatus::Closed | RmaStatus::Scrapped);
    let dup = rec.fault_codes.iter().any(|c| c == code);
    if closed | !rr3_code_ok(code) | dup {
        return Err(rr3_err("usage", "返修单已关闭、故障码非法或重复"));
    }
    let Ok(dur) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return Err(rr3_err("io", "系统时间早于 UNIX 纪元"));
    };
    let ts = dur.as_secs();
    rec.fault_codes.push(code.into());
    rec.updated_unix = ts;
    rec.history.push(RmaHist {
        ts,
        action: RmaAction::Diagnosed,
        operator: op.into(),
        result: RmaResult::Info,
        note: Some(format!("fault:{code}")),
    });
    if !rr3_rma_ok(rec) {
        return Err(rr3_err("usage", "故障码追加后返修记录约束非法"));
    }
    Ok(())
}

pub(crate) fn rr3_rma_swapped(rec: &mut RmaRec, new_sn: &str, op: &str) -> Result<(), Rr3Err> {
    if matches!(rec.status, RmaStatus::Closed | RmaStatus::Scrapped) {
        return Err(rr3_err("usage", "返修单已关闭，不得换板"));
    }
    if rec.swap.is_some() {
        return Err(rr3_err("usage", "返修单已登记换板映射，不得重复"));
    }
    if !rr3_sn_ok(new_sn) || new_sn == rec.sn {
        return Err(rr3_err("usage", "新 SN 形制非法或与原 SN 相同"));
    }
    let Ok(dur) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return Err(rr3_err("io", "系统时间早于 UNIX 纪元"));
    };
    let ts = dur.as_secs();
    rec.swap = Some(RmaSwap {
        old_sn: rec.sn.clone(),
        new_sn: new_sn.into(),
    });
    rec.status = RmaStatus::Replaced;
    rec.updated_unix = ts;
    rec.history.push(RmaHist {
        ts,
        action: RmaAction::Swapped,
        operator: op.into(),
        result: RmaResult::Pass,
        note: None,
    });
    if !rr3_rma_ok(rec) {
        return Err(rr3_err("usage", "换板后返修记录约束非法"));
    }
    Ok(())
}
