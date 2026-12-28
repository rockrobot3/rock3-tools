// SPDX-License-Identifier: Apache-2.0
//! Pi 首启供给文件生成（S45-3）：字段白名单/校验/原子写出，产物供镜像供给分区使用。

use std::sync::OnceLock;

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET, RR3_USAGE};
use crate::targets::{rr3_target_find, Rr3Target};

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

struct Rr3ProvOut {
    out: String,
    dry: bool,
    dev: Option<(String, String)>,
    root: Option<String>,
}

fn rr3_prov_note(r: &Rr3ProvOut) -> &'static str {
    if r.dev.is_some() {
        return "供给已写入设备 boot FAT 并回读一致";
    }
    if r.root.is_some() {
        return "供给已写入 host 配置树并回读一致";
    }
    if r.dry {
        return "供给文件未生成（--dry-run），供给分区注入未做（由 provision-image 消费执行）";
    }
    "供给文件已生成，供给分区注入未做（由 provision-image 消费执行）"
}

fn rr3_prov_fs_path(r: &Rr3ProvOut) -> (Option<String>, Option<String>) {
    match (&r.dev, &r.root) {
        (Some((fs, path)), _) => (Some(fs.clone()), Some(path.clone())),
        (_, Some(root)) => (Some("host-root".to_string()), Some(root.clone())),
        _ => (None, None),
    }
}

fn rr3_prov_json(target: &str, bytes: usize, r: &Rr3ProvOut) -> String {
    let injected = r.dev.is_some() || r.root.is_some();
    let (fs, path) = rr3_prov_fs_path(r);
    json!({
        "ok": true, "command": "provision", "target": target, "out": r.out,
        "fields": ["schema_version", "sku", "sn", "channel", "profile"], "bytes": bytes,
        "dry_run": r.dry, "partition_injected": injected, "readback": injected,
        "fs": fs, "path": path, "note": rr3_prov_note(r),
    })
    .to_string()
}

fn rr3_prov_text(target: &str, bytes: usize, r: &Rr3ProvOut) -> String {
    if let Some((fs, path)) = &r.dev {
        return format!(
            "供给 PASS: target={target} device_fs={fs} path={path} bytes={bytes} 回读一致"
        );
    }
    if let Some(path) = &r.root {
        return format!("供给 PASS: target={target} env_path={path} bytes={bytes} 回读一致");
    }
    if r.dry {
        format!(
            "供给预检 PASS（--dry-run 未写文件）: target={target} out={} bytes={bytes}；供给文件未生成，供给分区注入未做（由 provision-image 消费执行）",
            r.out
        )
    } else {
        format!(
            "供给 PASS: target={target} out={} bytes={bytes}；注意：供给文件已生成，供给分区注入未做（由 provision-image 消费执行）",
            r.out
        )
    }
}

fn rr3_prov_reply(a: &Rr3Args, target: &str, bytes: usize, r: &Rr3ProvOut) -> String {
    if a.has("--json") {
        rr3_prov_json(target, bytes, r)
    } else {
        rr3_prov_text(target, bytes, r)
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

fn rr3_prov_root_check(root: &str, doc: &str) -> Result<String, Rr3Err> {
    let dir = std::path::Path::new(root).join("etc/rockrobot3");
    let path = dir.join("rr3-provision.toml");
    let text = crate::manifest::rr3_read_cap(&path, 4096).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("供给回读失败: {e}"),
            "检查 host 根目录/权限",
        )
    })?;
    if text != doc {
        return Err(rr3_err(RR3_FLASH, "供给回读不一致", "检查存储/权限后重试"));
    }
    Ok(path.display().to_string())
}

fn rr3_prov_root_write(root: &str, doc: &str) -> Result<String, Rr3Err> {
    let dir = std::path::Path::new(root).join("etc/rockrobot3");
    std::fs::create_dir_all(&dir).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("host 配置目录创建失败: {e}"),
            "检查 --root 权限",
        )
    })?;
    let path = dir.join("rr3-provision.toml");
    let tmp = rr3_prov_tmp(&path.display().to_string());
    rr_ipc::rr3_atomic_store(&path, std::path::Path::new(&tmp), doc.as_bytes()).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("host 供给写入失败: {e}"),
            "检查 --root 权限",
        )
    })?;
    rr3_prov_root_check(root, doc)
}

fn rr3_prov_need(
    out: &Option<String>,
    dev: &Option<String>,
    root: &Option<String>,
) -> Result<(), Rr3Err> {
    if out.is_none() && dev.is_none() && root.is_none() {
        return Err(rr3_err(
            RR3_USAGE,
            "缺少 --out / --device / --root",
            "指定供给文件输出、boot FAT 设备或 host 配置根",
        ));
    }
    Ok(())
}

fn rr3_prov_dry_ok(dry: bool, dev: &Option<String>, root: &Option<String>) -> Result<(), Rr3Err> {
    if dry && (dev.is_some() || root.is_some()) {
        return Err(rr3_err(
            RR3_USAGE,
            "--dry-run 不得与 --device/--root 同用",
            "预检只校验字段，不写设备/配置树",
        ));
    }
    Ok(())
}

fn rr3_prov_root_ok(t: &Rr3Target, root: &Option<String>) -> Result<(), Rr3Err> {
    if root.is_some() && t.family != "host" {
        return Err(rr3_err(
            RR3_TARGET,
            format!("目标 {} 非 host 族，不能用 --root 注入配置", t.id),
            "block/rockchip 用 --device，或 --out 生成供给文件",
        ));
    }
    Ok(())
}

fn rr3_prov_out_do(out: &Option<String>, dry: bool, doc: &str) -> Result<(), Rr3Err> {
    if let Some(out) = out {
        if !dry {
            rr3_prov_write(out, doc)?;
        }
    }
    Ok(())
}

fn rr3_prov_dev_do(dev: &Option<String>, doc: &str) -> Result<Option<(String, String)>, Rr3Err> {
    match dev {
        Some(d) => Ok(Some(crate::prov_dev::rr3_prov_dev_inject(
            d,
            doc.as_bytes(),
        )?)),
        None => Ok(None),
    }
}

fn rr3_prov_root_do(root: &Option<String>, doc: &str) -> Result<Option<String>, Rr3Err> {
    match root {
        Some(r) => Ok(Some(rr3_prov_root_write(r, doc)?)),
        None => Ok(None),
    }
}

fn rr3_prov_apply(t: &Rr3Target, a: &Rr3Args, doc: &str) -> Result<Rr3ProvOut, Rr3Err> {
    let out = a.val("--out").map(str::to_string);
    let dev = a.val("--device").map(str::to_string);
    let root = a.val("--root").map(str::to_string);
    let dry = a.has("--dry-run");
    rr3_prov_need(&out, &dev, &root)?;
    rr3_prov_dry_ok(dry, &dev, &root)?;
    rr3_prov_root_ok(t, &root)?;
    rr3_prov_out_do(&out, dry, doc)?;
    let dev_out = rr3_prov_dev_do(&dev, doc)?;
    let root_out = rr3_prov_root_do(&root, doc)?;
    Ok(Rr3ProvOut {
        out: out.unwrap_or_default(),
        dry,
        dev: dev_out,
        root: root_out,
    })
}

pub fn rr3_cmd_provision(a: &Rr3Args) -> Result<String, Rr3Err> {
    let Ok(t) = a.req("--target").and_then(rr3_target_find) else {
        return Err(rr3_err(RR3_USAGE, "缺少或非法 --target", "检查 --target"));
    };
    let doc = rr3_prov_doc(a)?;
    let r = rr3_prov_apply(&t, a, &doc)?;
    Ok(rr3_prov_reply(a, &t.id, doc.len(), &r))
}

#[cfg(test)]
mod tests;
