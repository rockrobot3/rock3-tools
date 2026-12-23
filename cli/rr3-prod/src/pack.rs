// SPDX-License-Identifier: Apache-2.0
//! 装箱清单与出厂门：供给库与产测库交叉核对，与 `prod/packing.schema.json` 同源（S47-5）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::factory::{rr3_tests_load, Overall, TestRec};
use crate::fleet::rr3_write_atomic;
use crate::provision::{rr3_prov_all, Prov};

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
    let Ok(prov_rows) = rr3_prov_all(provs) else {
        return Err(rr3_err("config", "供给库读取/校验失败"));
    };
    let Ok(test_rows) = rr3_tests_load(tests) else {
        return Err(rr3_err("config", "产测库读取/校验失败"));
    };
    let items = rr3_pack_build(&prov_rows, &test_rows)?;
    let doc = PackDoc {
        schema: "rock3.packing.v1".into(),
        count: items.len() as u64,
        items,
    };
    let Ok(line) = serde_json::to_string(&doc) else {
        return Err(rr3_err("config", "装箱清单序列化失败"));
    };
    let Ok(()) = rr3_write_atomic(out, &line) else {
        return Err(rr3_err("io", format!("写入装箱清单失败 {out}")));
    };
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "pack", "packing": doc}).to_string()
    } else {
        format!("装箱清单 PASS: count={} out={out}", doc.count)
    })
}

/// `pack list --provisions <prov.jsonl> --tests <tests.jsonl> --out <packing.json>`（S47-5）
pub fn rr3_pack_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("list") {
        return Err(rr3_err("usage", "pack 仅支持 list"));
    }
    rr3_pack_list(&argv[2..])
}
