// SPDX-License-Identifier: Apache-2.0
//! 供给与校准记录校验：与 `prod/provisioning.schema.json` 同源（S47-4）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::scan::rr3_sn_ok;
use crate::station::{RR3_CHANNELS, RR3_SKUS};
use crate::unit::{rr3_hw_ok, rr3_ver_ok};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicBase {
    pub rms: f64,
    pub noise_floor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailAdc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thresholds: Option<Vec<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cal {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_baseline: Option<MicBase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_geometry: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rail_adc: Option<RailAdc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub servo_trim: Option<BTreeMap<String, f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oled_contrast: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prov {
    pub schema: String,
    pub sku: String,
    pub hw_rev: String,
    pub sn: String,
    pub batch: String,
    pub work_order: String,
    pub station: String,
    pub channel: String,
    pub device_key_ref: String,
    pub wifi_mac: String,
    pub factory_profile: String,
    pub test_limits_profile: String,
    pub calibration_timestamp: u64,
    pub calibration_version: String,
    pub calibration: Cal,
}

pub(crate) fn rr3_clen(v: &str, max: usize) -> bool {
    (1..=max).contains(&v.chars().count())
}

pub(crate) fn rr3_batch_ok(v: &str) -> bool {
    v.bytes()
        .all(|b| b.is_ascii_alphanumeric() | matches!(b, b'.' | b'_' | b'-'))
}

pub(crate) fn rr3_mac_ok(m: &str) -> bool {
    (m.len() == 17)
        & m.bytes().enumerate().all(|(i, b)| {
            let sep = i % 3 == 2;
            let hex = matches!(b, b'0'..=b'9' | b'A'..=b'F');
            sep & (b == b':') | !sep & hex
        })
}

fn rr3_keyref_ok(k: &str) -> bool {
    rr3_clen(k, 128)
        & !k.contains("PRIVATE KEY")
        & !k.contains("BEGIN ")
        & !k.to_ascii_uppercase().contains("PASSWORD")
}

fn rr3_cal_ok(c: &Cal) -> bool {
    let mic_ok = c
        .mic_baseline
        .as_ref()
        .is_none_or(|m| (m.rms >= 0.0) & (m.noise_floor >= 0.0));
    let geom_ok = c
        .mic_geometry
        .as_ref()
        .is_none_or(|g| g.chars().count() <= 64);
    let rail_ok = c
        .rail_adc
        .as_ref()
        .is_none_or(|r| r.thresholds.as_ref().is_none_or(|t| t.len() <= 8));
    let oled_ok = c.oled_contrast.as_ref().is_none_or(|v| *v <= 255);
    let loc_ok = c.locale.as_ref().is_none_or(|l| l.chars().count() <= 32);
    let tz_ok = c.timezone.as_ref().is_none_or(|t| t.chars().count() <= 64);
    [mic_ok, geom_ok, rail_ok, oled_ok, loc_ok, tz_ok]
        .into_iter()
        .all(|x| x)
}

fn rr3_prov_ok(p: &Prov) -> bool {
    let prof_ok = rr3_clen(&p.factory_profile, 64) & rr3_clen(&p.test_limits_profile, 64);
    [
        p.schema == "rock3.provisioning.v1",
        RR3_SKUS.contains(&p.sku.as_str()),
        RR3_CHANNELS.contains(&p.channel.as_str()),
        rr3_hw_ok(&p.hw_rev),
        rr3_sn_ok(&p.sn),
        rr3_clen(&p.batch, 32) & rr3_batch_ok(&p.batch),
        rr3_clen(&p.work_order, 32),
        rr3_clen(&p.station, 32),
        rr3_keyref_ok(&p.device_key_ref),
        rr3_mac_ok(&p.wifi_mac),
        prof_ok,
        rr3_ver_ok(&p.calibration_version),
        rr3_cal_ok(&p.calibration),
    ]
    .into_iter()
    .all(|x| x)
}

fn rr3_prov_load(file: &str) -> Result<Prov, Rr3Err> {
    let text = crate::args::rr3_read_text(file)
        .map_err(|e| rr3_err("io", format!("读取供给记录失败 {file}: {e}")))?;
    let rec: Prov = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("供给记录解析失败: {e}")))?;
    if rr3_prov_ok(&rec) {
        Ok(rec)
    } else {
        Err(rr3_err("config", "供给记录字段/约束非法"))
    }
}

fn rr3_prov_check(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let rec = rr3_prov_load(file)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "provision", "record": rec}).to_string()
    } else {
        format!(
            "供给记录校验 PASS: sn={} sku={} channel={} mac={}",
            rec.sn, rec.sku, rec.channel, rec.wifi_mac
        )
    })
}

fn rr3_prov_dup(records: &str, rec: &Prov) -> Result<(), Rr3Err> {
    let pairs = [
        ("sn", rec.sn.as_str(), "同一 SN 供给记录已存在"),
        (
            "wifi_mac",
            rec.wifi_mac.as_str(),
            "同一 MAC 已被其他设备占用",
        ),
    ];
    for (key, val, msg) in pairs {
        if crate::scan::rr3_line_has(records, key, val)? {
            return Err(rr3_err("usage", msg));
        }
    }
    Ok(())
}

fn rr3_prov_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let rec = rr3_prov_load(file)?;
    let _lk = crate::fleet::rr3_ledger_lock(records)?;
    rr3_prov_dup(records, &rec)?;
    let Ok(line) = serde_json::to_string(&rec) else {
        return Err(rr3_err("config", "供给记录序列化失败"));
    };
    crate::scan::rr3_append_line(records, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "provision", "record": rec}).to_string()
    } else {
        format!("供给登记 PASS: sn={} mac={}", rec.sn, rec.wifi_mac)
    })
}

pub(crate) fn rr3_prov_all(path: &str) -> Result<Vec<Prov>, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取供给库失败 {path}: {e}")))?;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut macs = std::collections::HashSet::new();
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(rec) = serde_json::from_str::<Prov>(line) else {
            return Err(rr3_err("config", format!("供给库第 {} 行解析失败", i + 1)));
        };
        if !rr3_prov_ok(&rec) {
            return Err(rr3_err("config", "供给库记录约束非法"));
        }
        if !seen.insert(rec.sn.clone()) | !macs.insert(rec.wifi_mac.clone()) {
            return Err(rr3_err("config", "供给库存在重复 SN 或 MAC"));
        }
        out.push(rec);
    }
    if out.is_empty() {
        return Err(rr3_err("config", "供给库为空"));
    }
    Ok(out)
}

fn rr3_prov_show(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let all = crate::fleet::rr3_ledger_read(records, rr3_prov_all)?;
    let Some(rec) = all.into_iter().find(|r| r.sn == sn) else {
        return Err(rr3_err("usage", "供给库无此 SN"));
    };
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "provision", "record": rec}).to_string()
    } else {
        format!(
            "供给查询 PASS: sn={} sku={} mac={}",
            rec.sn, rec.sku, rec.wifi_mac
        )
    })
}

fn rr3_prov_find<'a>(recs: &'a [Prov], sn: &str) -> Result<&'a Prov, Rr3Err> {
    recs.iter()
        .find(|r| r.sn == sn)
        .ok_or_else(|| rr3_err("usage", format!("供给库无此 SN: {sn}")))
}

fn rr3_prov_store(path: &str, recs: &[Prov]) -> Result<(), Rr3Err> {
    let rows: Result<Vec<String>, _> = recs.iter().map(serde_json::to_string).collect();
    let Ok(rows) = rows else {
        return Err(rr3_err("config", "供给记录序列化失败"));
    };
    crate::fleet::rr3_write_atomic(path, &format!("{}\n", rows.join("\n")))
}

fn rr3_prov_apply(rec: &mut Prov, bak: &Prov) {
    rec.calibration = bak.calibration.clone();
    rec.calibration_version = bak.calibration_version.clone();
    rec.calibration_timestamp = bak.calibration_timestamp;
    rec.factory_profile = bak.factory_profile.clone();
    rec.test_limits_profile = bak.test_limits_profile.clone();
}

fn rr3_prov_export(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let Some(out) = rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let recs = crate::fleet::rr3_ledger_read(records, rr3_prov_all)?;
    let rec = rr3_prov_find(&recs, sn)?;
    let Ok(body) = serde_json::to_string_pretty(rec) else {
        return Err(rr3_err("config", "供给记录序列化失败"));
    };
    crate::fleet::rr3_write_atomic(out, &body)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "provision", "backup": rec}).to_string()
    } else {
        format!(
            "校准导出 PASS: sn={sn} version={} out={out}",
            rec.calibration_version
        )
    })
}

fn rr3_prov_back(path: &str, sn: &str, want: &Prov) -> Result<(), Rr3Err> {
    let back = rr3_prov_all(path)?;
    let got = rr3_prov_find(&back, sn)?;
    let same = (got.calibration == want.calibration)
        & (got.calibration_version == want.calibration_version)
        & (got.calibration_timestamp == want.calibration_timestamp)
        & (got.factory_profile == want.factory_profile)
        & (got.test_limits_profile == want.test_limits_profile);
    same.then_some(())
        .ok_or_else(|| rr3_err("config", "校准恢复回读不一致"))
}

fn rr3_prov_restore(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(backup) = rr3_req(rest, "--backup") else {
        return Err(rr3_err("usage", "缺少 --backup"));
    };
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let bak = rr3_prov_load(backup)?;
    let _lk = crate::fleet::rr3_ledger_lock(records)?;
    let mut recs = rr3_prov_all(records)?;
    let Some(rec) = recs.iter_mut().find(|r| r.sn == sn) else {
        return Err(rr3_err("usage", format!("供给库无此 SN: {sn}")));
    };
    rr3_prov_apply(rec, &bak);
    let updated = rec.clone();
    rr3_prov_store(records, &recs)?;
    rr3_prov_back(records, sn, &updated)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "provision", "record": updated, "source_sn": bak.sn})
            .to_string()
    } else {
        format!(
            "校准恢复 PASS: sn={sn} from={} version={} out={records}",
            bak.sn, updated.calibration_version
        )
    })
}

type ProvCmd = fn(&[String]) -> Result<String, Rr3Err>;

/// `provision check/add/show/export/restore`（S47-4/S48-3 供给与校准）
pub fn rr3_provision_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, ProvCmd); 5] = [
        ("check", rr3_prov_check),
        ("add", rr3_prov_add),
        ("show", rr3_prov_show),
        ("export", rr3_prov_export),
        ("restore", rr3_prov_restore),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err(
            "usage",
            "provision 仅支持 check/add/show/export/restore",
        ));
    };
    run(&argv[2..])
}
