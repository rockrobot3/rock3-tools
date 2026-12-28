// SPDX-License-Identifier: Apache-2.0
//! Pi 首启供给文件生成（S45-3）：字段白名单/校验/原子写出，产物供镜像供给分区使用。

use std::sync::OnceLock;

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET, RR3_USAGE};
use crate::targets::rr3_target_find;

pub(crate) const PROV_FIELDS: [&str; 4] = ["sku", "sn", "channel", "profile"];
const PROV_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-:";
const PROV_CHANNELS: [&str; 3] = ["factory", "stable", "beta"];

/// SKU 合法集（R3-a1 删死 SKU）：装配单索引 profile 名 ∪ 镜像清单目标集，
/// 不再硬编码；无真值 SKU 自然退场。
fn rr3_prov_skus() -> &'static [String] {
    static SKUS: OnceLock<Vec<String>> = OnceLock::new();
    SKUS.get_or_init(|| {
        let mut out: Vec<String> = Vec::new();
        let idx: toml::Value =
            toml::from_str(include_str!("../../../../rock3-profiles/index.toml"))
                .unwrap_or(toml::Value::Table(Default::default()));
        if let Some(arr) = idx.get("profile").and_then(toml::Value::as_array) {
            for p in arr {
                if let Some(n) = p.get("name").and_then(toml::Value::as_str) {
                    out.push(n.to_string());
                }
            }
        }
        if let Ok(list) = crate::targets::rr3_targets() {
            out.extend(list.into_iter().map(|t| t.id));
        }
        out.sort();
        out.dedup();
        out
    })
}

fn rr3_prov_sn_ok(v: &str) -> bool {
    (4..=32).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

pub(crate) fn rr3_prov_field_ok(field: &str, v: &str) -> bool {
    if field == "sn" {
        return rr3_prov_sn_ok(v);
    }
    if field == "channel" {
        return PROV_CHANNELS.contains(&v);
    }
    if field == "sku" {
        return rr3_prov_skus().iter().any(|s| s == v);
    }
    true
}

pub(crate) fn rr3_prov_ok(v: &str) -> bool {
    (1..=128).contains(&v.len()) && v.chars().all(|c| PROV_CHARS.contains(c))
}

/// 消费既有 provision TOML：白名单/字段形制/枚举与 `rr3_prov_doc` 同源，多键即拒。
pub(crate) fn rr3_prov_check_text(doc: &str) -> Result<(), Rr3Err> {
    let bad = || {
        rr3_err(
            RR3_USAGE,
            "供给 TOML 不符白名单/形制",
            "只允许 schema_version=1 与 sku/sn/channel/profile 五字段",
        )
    };
    let parsed: toml::Value = doc.parse().map_err(|_| bad())?;
    let Some(tbl) = parsed.as_table() else {
        return Err(bad());
    };
    let base = (tbl.len() == PROV_FIELDS.len() + 1)
        & (tbl.get("schema_version").and_then(toml::Value::as_str) == Some("1"));
    let fields = PROV_FIELDS.iter().all(|f| {
        tbl.get(*f)
            .and_then(toml::Value::as_str)
            .is_some_and(|v| rr3_prov_ok(v) & rr3_prov_field_ok(f, v))
    });
    (base & fields).then_some(()).ok_or_else(bad)
}

fn rr3_prov_get(a: &Rr3Args, flag: &str) -> Result<String, Rr3Err> {
    let Ok(v) = a.req(flag) else {
        return Err(rr3_err(
            RR3_USAGE,
            format!("缺少供给字段 {flag}"),
            "检查产线供给参数",
        ));
    };
    if !rr3_prov_ok(v) {
        return Err(rr3_err(
            RR3_USAGE,
            format!("供给字段 {flag} 形制非法（仅 [A-Za-z0-9._:-]，<=128）"),
            "检查产线供给参数",
        ));
    }
    Ok(v.to_string())
}

fn rr3_prov_doc(a: &Rr3Args) -> Result<String, Rr3Err> {
    let mut out = String::from("schema_version = \"1\"\n");
    for f in PROV_FIELDS {
        let v = rr3_prov_get(a, &format!("--{f}"))?;
        if !rr3_prov_field_ok(f, &v) {
            return Err(rr3_err(
                RR3_USAGE,
                format!("供给字段 {f} 不符合 prod 契约枚举/形制"),
                "检查 provisioning.schema.json 与 SKU 矩阵",
            ));
        }
        out.push_str(&format!("{f} = \"{v}\"\n"));
    }
    Ok(out)
}

fn rr3_prov_json(target: &str, out: &str, bytes: usize, dry: bool) -> String {
    let note = if dry {
        "供给文件未生成（--dry-run），供给分区注入未做（由 provision-image 消费执行）"
    } else {
        "供给文件已生成，供给分区注入未做（由 provision-image 消费执行）"
    };
    json!({
        "ok": true, "command": "provision", "target": target, "out": out,
        "fields": ["schema_version", "sku", "sn", "channel", "profile"], "bytes": bytes,
        "dry_run": dry, "partition_injected": false, "note": note,
    })
    .to_string()
}

fn rr3_prov_text(target: &str, out: &str, bytes: usize, dry: bool) -> String {
    if dry {
        format!(
            "供给预检 PASS（--dry-run 未写文件）: target={target} out={out} bytes={bytes}；供给文件未生成，供给分区注入未做（由 provision-image 消费执行）"
        )
    } else {
        format!(
            "供给 PASS: target={target} out={out} bytes={bytes}；注意：供给文件已生成，供给分区注入未做（由 provision-image 消费执行）"
        )
    }
}

fn rr3_prov_reply(a: &Rr3Args, target: &str, out: &str, bytes: usize, dry: bool) -> String {
    if a.has("--json") {
        rr3_prov_json(target, out, bytes, dry)
    } else {
        rr3_prov_text(target, out, bytes, dry)
    }
}

/// 临时名 pid 唯一（S49-426）：固定 `{out}.tmp` 会被并发产线供给共用中间态，
/// 且残留目录/异形件卡死后续写入；与 bootconf/boot/ota-ctl 同纪律。
fn rr3_prov_tmp(out: &str) -> String {
    format!("{out}.{}.tmp", std::process::id())
}

fn rr3_prov_write(out: &str, doc: &str) -> Result<(), Rr3Err> {
    let tmp = rr3_prov_tmp(out);
    rr_ipc::rr3_atomic_store(
        std::path::Path::new(out),
        std::path::Path::new(&tmp),
        doc.as_bytes(),
    )
    .map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("供给写入失败: {e}"),
            "检查 --out 目录/权限",
        )
    })
}

pub fn rr3_cmd_provision(a: &Rr3Args) -> Result<String, Rr3Err> {
    let Ok(t) = a.req("--target").and_then(rr3_target_find) else {
        return Err(rr3_err(RR3_USAGE, "缺少或非法 --target", "检查 --target"));
    };
    if t.family != "block" {
        return Err(rr3_err(
            RR3_TARGET,
            "首启供给仅支持块设备目标（pi4b）",
            "检查 --target",
        ));
    }
    let doc = rr3_prov_doc(a)?;
    let Ok(out) = a.req("--out") else {
        return Err(rr3_err(RR3_USAGE, "缺少 --out", "指定供给文件输出路径"));
    };
    let dry = a.has("--dry-run");
    if !dry {
        rr3_prov_write(out, &doc)?;
    }
    Ok(rr3_prov_reply(a, &t.id, out, doc.len(), dry))
}

#[cfg(test)]
mod tests;
