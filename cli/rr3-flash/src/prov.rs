// SPDX-License-Identifier: Apache-2.0
//! Pi 首启供给文件生成（S45-3）：字段白名单/校验/原子写出，产物供镜像供给分区使用。

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET, RR3_USAGE};
use crate::targets::rr3_target_find;

const PROV_FIELDS: [&str; 4] = ["sku", "sn", "channel", "profile"];
const PROV_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-:";
const PROV_SKUS: [&str; 6] = [
    "esp32-mini",
    "esp32s3-mini",
    "pi4b-solo",
    "rk3566-zero3",
    "spacemit-k1",
    "spacemit-k3",
];
const PROV_CHANNELS: [&str; 3] = ["factory", "stable", "beta"];

fn rr3_prov_sn_ok(v: &str) -> bool {
    (4..=32).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn rr3_prov_field_ok(field: &str, v: &str) -> bool {
    match field {
        "sn" => rr3_prov_sn_ok(v),
        "sku" => PROV_SKUS.contains(&v),
        "channel" => PROV_CHANNELS.contains(&v),
        _ => true,
    }
}

fn rr3_prov_ok(v: &str) -> bool {
    (1..=128).contains(&v.len()) && v.chars().all(|c| PROV_CHARS.contains(c))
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
        let Ok(v) = rr3_prov_get(a, &format!("--{f}")) else {
            return Err(rr3_err(
                RR3_USAGE,
                format!("供给字段 {f} 非法或缺失"),
                "检查产线供给参数",
            ));
        };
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
    json!({
        "ok": true, "command": "provision", "target": target, "out": out,
        "fields": ["schema_version", "sku", "sn", "channel", "profile"], "bytes": bytes, "dry_run": dry,
    })
    .to_string()
}

fn rr3_prov_text(target: &str, out: &str, bytes: usize, dry: bool) -> String {
    if dry {
        format!("供给预检 PASS（--dry-run 未写文件）: target={target} out={out} bytes={bytes}")
    } else {
        format!("供给 PASS: target={target} out={out} bytes={bytes}")
    }
}

fn rr3_prov_reply(a: &Rr3Args, target: &str, out: &str, bytes: usize, dry: bool) -> String {
    if a.has("--json") {
        rr3_prov_json(target, out, bytes, dry)
    } else {
        rr3_prov_text(target, out, bytes, dry)
    }
}

fn rr3_prov_write(out: &str, doc: &str) -> Result<(), Rr3Err> {
    let tmp = format!("{out}.tmp");
    std::fs::write(&tmp, doc)
        .and_then(|_| std::fs::rename(&tmp, out))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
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
    let Ok(doc) = rr3_prov_doc(a) else {
        return Err(rr3_err(
            RR3_USAGE,
            "供给字段非法或缺失",
            "检查 --sku/--sn/--channel/--profile",
        ));
    };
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
