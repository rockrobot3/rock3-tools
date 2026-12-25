// SPDX-License-Identifier: Apache-2.0
//! 标签模板与导出：由履历库生成出厂标签（二维码载荷不含密钥），与 `prod/label.schema.json` 同源（S47-5）。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::fleet::rr3_write_atomic;
use crate::unit::{rr3_unit_load, UnitRec};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelItem {
    pub sn: String,
    pub sku: String,
    pub hw_rev: String,
    pub batch: String,
    pub firmware_version: String,
    pub qr_payload: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelDoc {
    pub schema: String,
    pub count: u64,
    pub labels: Vec<LabelItem>,
}

fn rr3_days(year: usize, month: usize) -> usize {
    const DIM: [usize; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    DIM.get(month.wrapping_sub(1)).copied().unwrap_or(0) + usize::from(month == 2 && leap)
}

fn rr3_date_ok(v: &str) -> bool {
    let b = v.as_bytes();
    let shape_ok = (b.len() == 10)
        & (b.get(4) == Some(&b'-'))
        & (b.get(7) == Some(&b'-'))
        & b.iter()
            .enumerate()
            .all(|(i, c)| [4, 7].contains(&i) | c.is_ascii_digit());
    if !shape_ok {
        return false;
    }
    let num = |o: usize| usize::from(b[o] - b'0') * 10 + usize::from(b[o + 1] - b'0');
    let (year, month, day) = (num(0) * 100 + num(2), num(5), num(8));
    (1..=rr3_days(year, month)).contains(&day)
}

fn rr3_batch_ok(v: &str) -> bool {
    v.bytes()
        .all(|b| b.is_ascii_alphanumeric() | matches!(b, b'.' | b'_' | b'-'))
}

fn rr3_qr_payload(rec: &UnitRec) -> String {
    format!(
        "rock3://unit?sn={}&sku={}&hw={}&batch={}&fw={}",
        rec.sn, rec.sku, rec.hw_rev, rec.batch, rec.firmware_version
    )
}

fn rr3_label_one(rec: &UnitRec, date: Option<&str>) -> Option<LabelItem> {
    rr3_batch_ok(&rec.batch).then(|| LabelItem {
        sn: rec.sn.clone(),
        sku: rec.sku.clone(),
        hw_rev: rec.hw_rev.clone(),
        batch: rec.batch.clone(),
        firmware_version: rec.firmware_version.clone(),
        qr_payload: rr3_qr_payload(rec),
        date: date.map(str::to_string),
    })
}

fn rr3_label_build(
    recs: &[UnitRec],
    batch: Option<&str>,
    date: Option<&str>,
) -> Result<Vec<LabelItem>, Rr3Err> {
    let picked = recs.iter().filter(|r| batch.is_none_or(|b| r.batch == b));
    let labels: Option<Vec<LabelItem>> = picked.map(|r| rr3_label_one(r, date)).collect();
    let Some(labels) = labels else {
        return Err(rr3_err("config", "履历批次含非法字符，无法生成标签"));
    };
    if labels.is_empty() {
        return Err(rr3_err("config", "无可生成标签的设备"));
    }
    Ok(labels)
}

fn rr3_label_export(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(out) = rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let date = rr3_req(rest, "--date");
    if !date.is_none_or(rr3_date_ok) {
        return Err(rr3_err("usage", "日期须为 YYYY-MM-DD"));
    }
    let batch = rr3_req(rest, "--batch");
    let bad_batch = batch.is_some_and(|b| b.is_empty() | !rr3_batch_ok(b));
    if bad_batch {
        return Err(rr3_err("usage", "批次须非空且仅含字母数字 . _ -"));
    }
    let recs = rr3_unit_load(records)?;
    let labels = rr3_label_build(&recs, batch, date)?;
    let doc = LabelDoc {
        schema: "rock3.label.v1".into(),
        count: labels.len() as u64,
        labels,
    };
    let Ok(line) = serde_json::to_string(&doc) else {
        return Err(rr3_err("config", "标签清单序列化失败"));
    };
    rr3_write_atomic(out, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "label", "labels": doc}).to_string()
    } else {
        format!("标签导出 PASS: count={} out={out}", doc.count)
    })
}

/// `label export --records <unit.jsonl> --out <labels.json> [--batch <B>] [--date YYYY-MM-DD] [--json]`（S47-5）
pub fn rr3_label_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("export") {
        return Err(rr3_err("usage", "label 仅支持 export"));
    }
    rr3_label_export(&argv[2..])
}
