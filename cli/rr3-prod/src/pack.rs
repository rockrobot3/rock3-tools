// SPDX-License-Identifier: Apache-2.0
//! 装箱清单与出厂门：供给库与产测库交叉核对，与 `prod/packing.schema.json` 同源（S47-5）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_now, rr3_req, Rr3Err};
use crate::factory::{rr3_tests_load, Overall, TestRec};
use crate::fleet::rr3_write_atomic;
use crate::provision::{rr3_batch_ok, rr3_clen, rr3_mac_ok, rr3_prov_all, Prov};
use crate::scan::rr3_sn_ok;
use crate::station::{RR3_CHANNELS, RR3_SKUS};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackItem {
    pub sn: String,
    pub sku: String,
    pub batch: String,
    pub channel: String,
    pub wifi_mac: String,
    pub test_profile: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackDoc {
    pub schema: String,
    pub count: u64,
    pub items: Vec<PackItem>,
}

fn rr3_pack_build(provs: &[Prov], tests: &[TestRec]) -> Result<Vec<PackItem>, Rr3Err> {
    let by_sn: BTreeMap<&str, &TestRec> = tests.iter().map(|t| (t.sn.as_str(), t)).collect();
    let mut items = Vec::new();
    for p in provs {
        let Some(t) = by_sn.get(p.sn.as_str()) else {
            return Err(rr3_err(
                "config",
                format!("缺少产测记录，禁止装箱: {}", p.sn),
            ));
        };
        if t.overall != Overall::Pass {
            return Err(rr3_err("config", format!("产测未通过，禁止装箱: {}", p.sn)));
        }
        if (t.sku != p.sku) | (t.test_limits_profile != p.test_limits_profile) {
            return Err(rr3_err(
                "config",
                format!("产测与供给不一致，禁止装箱: {}", p.sn),
            ));
        }
        items.push(PackItem {
            sn: p.sn.clone(),
            sku: p.sku.clone(),
            batch: p.batch.clone(),
            channel: p.channel.clone(),
            wifi_mac: p.wifi_mac.clone(),
            test_profile: t.test_limits_profile.clone(),
        });
    }
    Ok(items)
}

fn rr3_pack_list(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(provs) = rr3_req(rest, "--provisions") else {
        return Err(rr3_err("usage", "缺少 --provisions"));
    };
    let Some(tests) = rr3_req(rest, "--tests") else {
        return Err(rr3_err("usage", "缺少 --tests"));
    };
    let Some(out) = rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let prov_rows = crate::fleet::rr3_ledger_read(provs, rr3_prov_all)?;
    let test_rows = crate::fleet::rr3_ledger_read(tests, rr3_tests_load)?;
    let items = rr3_pack_build(&prov_rows, &test_rows)?;
    let doc = PackDoc {
        schema: "rock3.packing.v1".into(),
        count: items.len() as u64,
        items,
    };
    let Ok(line) = serde_json::to_string(&doc) else {
        return Err(rr3_err("config", "装箱清单序列化失败"));
    };
    rr3_write_atomic(out, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "pack", "packing": doc}).to_string()
    } else {
        format!("装箱清单 PASS: count={} out={out}", doc.count)
    })
}

fn rr3_pack_item_ok(i: &PackItem) -> bool {
    [
        rr3_sn_ok(&i.sn),
        RR3_SKUS.contains(&i.sku.as_str()),
        RR3_CHANNELS.contains(&i.channel.as_str()),
        rr3_clen(&i.batch, 32) & rr3_batch_ok(&i.batch),
        rr3_mac_ok(&i.wifi_mac),
        rr3_clen(&i.test_profile, 64),
    ]
    .into_iter()
    .all(|x| x)
}

fn rr3_pack_load(path: &str) -> Result<PackDoc, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取装箱清单失败 {path}: {e}")))?;
    let doc: PackDoc = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("装箱清单解析失败: {e}")))?;
    let mut seen = std::collections::HashSet::new();
    let uniq = doc.items.iter().all(|i| seen.insert(i.sn.as_str()));
    let shape_ok = (doc.count == doc.items.len() as u64)
        & (doc.schema == "rock3.packing.v1")
        & !doc.items.is_empty()
        & uniq
        & doc.items.iter().all(rr3_pack_item_ok);
    if !shape_ok {
        return Err(rr3_err("config", "装箱清单字段/形制约束非法"));
    }
    Ok(doc)
}

fn rr3_pack_scan(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(packing) = rr3_req(rest, "--packing") else {
        return Err(rr3_err("usage", "缺少 --packing"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let Some(ledger) = rr3_req(rest, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let doc = rr3_pack_load(packing)?;
    let Some(item) = doc.items.iter().find(|i| i.sn == sn) else {
        return Err(rr3_err(
            "config",
            format!("SN 不在装箱清单，禁止装箱: {sn}"),
        ));
    };
    let _lk = crate::fleet::rr3_ledger_lock(ledger)?;
    let dup = crate::scan::rr3_line_has(ledger, "sn", sn)
        .map_err(|e| rr3_err("config", format!("装箱扫码库读取失败: {}", e.msg)))?;
    if dup {
        return Err(rr3_err("usage", format!("重复装箱扫码: sn={sn}")));
    }
    let line = json!({
        "ts": rr3_now(), "sn": item.sn, "sku": item.sku, "batch": item.batch,
    })
    .to_string();
    crate::scan::rr3_append_line(ledger, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "pack", "scan": item}).to_string()
    } else {
        format!("装箱扫码 PASS: sn={sn} sku={}", item.sku)
    })
}

type PackCmd = fn(&[String]) -> Result<String, Rr3Err>;

/// `pack list|scan`（S47-5）
pub fn rr3_pack_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, PackCmd); 2] = [("list", rr3_pack_list), ("scan", rr3_pack_scan)];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "pack 仅支持 list/scan"));
    };
    run(&argv[2..])
}
