// SPDX-License-Identifier: Apache-2.0
//! 单台设备履历解析与契约校验：与 `prod/unit-record.schema.json` 同源。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, Rr3Err};
use crate::scan::{rr3_code_ok, rr3_sn_ok};
use crate::station::{RR3_CHANNELS, RR3_SKUS};

pub(crate) const RR3_STATUS: [&str; 5] = ["active", "quarantine", "rework", "rma", "retired"];
const RR3_EV_KINDS: [&str; 6] = [
    "provisioned",
    "flashed",
    "tested",
    "reworked",
    "rma",
    "released",
];
const RR3_EV_RESULTS: [&str; 3] = ["pass", "fail", "info"];

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnitEvent {
    pub ts: u64,
    pub kind: String,
    pub station: String,
    pub result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnitRec {
    pub schema: String,
    pub sn: String,
    pub sku: String,
    pub hw_rev: String,
    pub batch: String,
    pub work_order: String,
    pub channel: String,
    pub status: String,
    pub firmware_version: String,
    pub manifest_digest: String,
    pub provisioning_ref: String,
    pub created_unix: u64,
    pub updated_unix: u64,
    pub events: Vec<UnitEvent>,
}

fn rr3_ev_ok(e: &UnitEvent) -> bool {
    let code_ok = e.error_code.as_deref().is_none_or(rr3_code_ok);
    let note_ok = e.note.as_deref().is_none_or(|n| n.chars().count() <= 128);
    let st_ok = (1..=32).contains(&e.station.chars().count());
    st_ok
        & RR3_EV_KINDS.contains(&e.kind.as_str())
        & RR3_EV_RESULTS.contains(&e.result.as_str())
        & code_ok
        & note_ok
}

pub(crate) fn rr3_hw_ok(v: &str) -> bool {
    (1..=32).contains(&v.len())
        && v.bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

pub(crate) fn rr3_ver_ok(v: &str) -> bool {
    v.split('.').count() == 3
        && v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn rr3_sha_ok(v: &str) -> bool {
    v.strip_prefix("sha256:")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

pub(crate) fn rr3_len_ok(v: &str) -> bool {
    (1..=32).contains(&v.len())
}

fn rr3_check_ident(raw: &UnitRec) -> Result<(), Rr3Err> {
    if raw.schema != "rock3.unit-record.v1" {
        return Err(rr3_err(
            "config",
            format!("履历 schema 不符: {}", raw.schema),
        ));
    }
    if !rr3_sn_ok(&raw.sn) {
        return Err(rr3_err("config", format!("履历 SN 形制非法: {}", raw.sn)));
    }
    let enums = [
        ("sku", raw.sku.as_str(), &RR3_SKUS[..]),
        ("channel", raw.channel.as_str(), &RR3_CHANNELS[..]),
        ("status", raw.status.as_str(), &RR3_STATUS[..]),
    ];
    if let Some((field, value, _)) = enums
        .iter()
        .find(|(_, value, allowed)| !allowed.contains(value))
    {
        return Err(rr3_err("config", format!("履历字段 {field} 非法: {value}")));
    }
    Ok(())
}

fn rr3_check_pat(raw: &UnitRec) -> Result<(), Rr3Err> {
    let checks = [
        (
            rr3_hw_ok(&raw.hw_rev),
            format!("履历 hw_rev 非法: {}", raw.hw_rev),
        ),
        (
            rr3_ver_ok(&raw.firmware_version),
            format!("履历固件版本非法: {}", raw.firmware_version),
        ),
        (
            rr3_sha_ok(&raw.manifest_digest),
            "履历 manifest_digest 非 sha256 摘要".to_string(),
        ),
        (
            rr3_sha_ok(&raw.provisioning_ref),
            "履历 provisioning_ref 非 sha256 摘要".to_string(),
        ),
    ];
    if let Some((_, msg)) = checks.iter().find(|(ok, _)| !*ok) {
        return Err(rr3_err("config", msg));
    }
    Ok(())
}

fn rr3_check_misc(raw: &UnitRec) -> Result<(), Rr3Err> {
    let checks = [
        (
            rr3_len_ok(&raw.batch) & rr3_len_ok(&raw.work_order),
            "履历 batch/work_order 长度越界",
        ),
        (!raw.events.is_empty(), "履历 events 不得为空"),
        (raw.events.iter().all(rr3_ev_ok), "履历事件字段/约束非法"),
        (
            raw.events
                .iter()
                .all(|e| (raw.created_unix..=raw.updated_unix).contains(&e.ts)),
            "履历事件时间戳越出 created..updated 区间",
        ),
        (
            raw.created_unix <= raw.updated_unix,
            "履历时间戳倒挂（created > updated）",
        ),
    ];
    if let Some((_, msg)) = checks.iter().find(|(ok, _)| !*ok) {
        return Err(rr3_err("config", *msg));
    }
    Ok(())
}

/// 解析并校验一条履历 JSON；未知字段/缺字段/类型错由 serde 拒绝。
pub fn rr3_unit_parse(line: &str) -> Result<UnitRec, Rr3Err> {
    let raw: UnitRec = serde_json::from_str(line)
        .map_err(|e| rr3_err("config", format!("履历 JSON 解析失败: {e}")))?;
    rr3_check_ident(&raw)?;
    rr3_check_pat(&raw)?;
    rr3_check_misc(&raw)?;
    Ok(raw)
}

pub(crate) fn rr3_unit_load(path: &str) -> Result<Vec<UnitRec>, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取履历库失败 {path}: {e}")))?;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let rec = rr3_unit_parse(line)
            .map_err(|e| rr3_err("config", format!("履历库第 {} 行: {}", i + 1, e.msg)))?;
        if !seen.insert(rec.sn.clone()) {
            return Err(rr3_err("config", "履历库存在重复 SN"));
        }
        out.push(rec);
    }
    Ok(out)
}

fn rr3_unit_lookup(path: &str, sn: &str) -> Result<UnitRec, Rr3Err> {
    let recs = rr3_unit_load(path)?;
    recs.into_iter()
        .find(|r| r.sn == sn)
        .ok_or_else(|| rr3_err("config", format!("履历库未找到 SN {sn}")))
}

fn rr3_ev_build(rest: &[String]) -> Result<UnitEvent, Rr3Err> {
    let Some(kind) = crate::args::rr3_req(rest, "--kind") else {
        return Err(rr3_err("usage", "缺少 --kind"));
    };
    let Some(station) = crate::args::rr3_req(rest, "--station") else {
        return Err(rr3_err("usage", "缺少 --station"));
    };
    let Some(result) = crate::args::rr3_req(rest, "--result") else {
        return Err(rr3_err("usage", "缺少 --result"));
    };
    let ts = crate::args::rr3_req(rest, "--ts")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|e| rr3_err("usage", format!("--ts 非法: {e}")))
        })
        .transpose()?
        .unwrap_or_else(crate::args::rr3_now);
    let ev = UnitEvent {
        ts,
        kind: kind.to_string(),
        station: station.to_string(),
        result: result.to_string(),
        error_code: crate::args::rr3_req(rest, "--code").map(str::to_string),
        note: crate::args::rr3_req(rest, "--note").map(str::to_string),
    };
    if !rr3_ev_ok(&ev) {
        return Err(rr3_err("config", "履历事件字段/约束非法"));
    }
    Ok(ev)
}

fn rr3_ev_apply(rec: &mut UnitRec, rest: &[String], ev: UnitEvent) -> Result<(), Rr3Err> {
    if ev.ts < rec.created_unix {
        return Err(rr3_err("config", "事件时间早于履历创建时间"));
    }
    if let Some(st) = crate::args::rr3_req(rest, "--status") {
        if !RR3_STATUS.contains(&st) {
            return Err(rr3_err("config", format!("履历状态非法: {st}")));
        }
        rec.status = st.to_string();
    }
    rec.updated_unix = rec.updated_unix.max(ev.ts);
    rec.events.push(ev);
    Ok(())
}

fn rr3_unit_check(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = crate::args::rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let text = crate::args::rr3_read_text(file)
        .map_err(|e| rr3_err("io", format!("读取履历文件失败 {file}: {e}")))?;
    let rec = rr3_unit_parse(&text)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "unit", "record": rec}).to_string()
    } else {
        format!(
            "履历校验 PASS: sn={} sku={} status={} fw={} events={}",
            rec.sn,
            rec.sku,
            rec.status,
            rec.firmware_version,
            rec.events.len()
        )
    })
}

fn rr3_unit_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = crate::args::rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(file) = crate::args::rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let text = crate::args::rr3_read_text(file)
        .map_err(|e| rr3_err("io", format!("读取履历文件失败 {file}: {e}")))?;
    let rec = rr3_unit_parse(&text)?;
    let _lk = crate::fleet::rr3_ledger_lock(records)?;
    let dup = crate::scan::rr3_line_has(records, "sn", &rec.sn)
        .map_err(|e| rr3_err("config", format!("履历库读取失败: {}", e.msg)))?;
    if dup {
        return Err(rr3_err("usage", format!("履历库已存在 SN: {}", rec.sn)));
    }
    let Ok(line) = serde_json::to_string(&rec) else {
        return Err(rr3_err("config", "履历记录序列化失败"));
    };
    crate::scan::rr3_append_line(records, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "unit", "record": rec}).to_string()
    } else {
        format!(
            "履历登记 PASS: sn={} status={} events={}",
            rec.sn,
            rec.status,
            rec.events.len()
        )
    })
}

fn rr3_unit_event(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = crate::args::rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(sn) = crate::args::rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let ev = rr3_ev_build(rest)?;
    let _lk = crate::fleet::rr3_ledger_lock(records)?;
    let mut recs = rr3_unit_load(records)?;
    let Some(rec) = recs.iter_mut().find(|r| r.sn == sn) else {
        return Err(rr3_err("config", format!("履历库未找到 SN {sn}")));
    };
    let kind = ev.kind.clone();
    rr3_ev_apply(rec, rest, ev)?;
    let updated = rec.clone();
    let rows: Result<Vec<String>, _> = recs.iter().map(serde_json::to_string).collect();
    let Ok(rows) = rows else {
        return Err(rr3_err("config", "履历记录序列化失败"));
    };
    crate::fleet::rr3_write_atomic(records, &format!("{}\n", rows.join("\n")))?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "unit", "record": updated}).to_string()
    } else {
        format!(
            "履历事件 PASS: sn={} kind={} status={} events={}",
            updated.sn,
            kind,
            updated.status,
            updated.events.len()
        )
    })
}

fn rr3_unit_lookup_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = crate::args::rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(sn) = crate::args::rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let rec = crate::fleet::rr3_ledger_read(records, |p| rr3_unit_lookup(p, sn))?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "unit", "record": rec}).to_string()
    } else {
        format!(
            "履历查询 PASS: sn={} sku={} status={} fw={} events={}",
            rec.sn,
            rec.sku,
            rec.status,
            rec.firmware_version,
            rec.events.len()
        )
    })
}

/// `unit check/add/event/lookup`（S47-2/S47-6/S48-3）
type UnitCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_unit_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, UnitCmd); 4] = [
        ("check", rr3_unit_check),
        ("add", rr3_unit_add),
        ("event", rr3_unit_event),
        ("lookup", rr3_unit_lookup_cmd),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "unit 仅支持 check/add/event/lookup"));
    };
    run(&argv[2..])
}
