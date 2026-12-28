// SPDX-License-Identifier: Apache-2.0
//! 计划前校验（S43）：目标/模式匹配与 ESP 分区表一致性门，以及烧录计划构造。

use std::path::Path;

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_TARGET};
use crate::manifest::{rr3_manifest_load, Rr3Artifact, Rr3Manifest};
use crate::targets::{rr3_target_find, Rr3Target};
use crate::verify::{rr3_manifest_verify, Rr3Check};

pub(super) fn rr3_plan_part(t: &Rr3Target, m: &Rr3Manifest, mode: &str) -> Result<(), Rr3Err> {
    if t.family == "esp32" {
        crate::part::rr3_esp_part_check(m, mode)?;
    }
    Ok(())
}

pub(super) fn rr3_plan_match(t: &Rr3Target, m: &Rr3Manifest, mode: &str) -> Result<(), Rr3Err> {
    if m.target != t.id {
        return Err(rr3_err(
            RR3_TARGET,
            format!("清单目标 {} 与 --target {} 不一致", m.target, t.id),
            "使用与目标匹配的清单，禁止错板烧录",
        ));
    }
    if !t.modes.iter().any(|x| x == mode) {
        return Err(rr3_err(
            RR3_TARGET,
            format!(
                "目标 {} 不支持模式 {mode}（支持: {}）",
                t.id,
                t.modes.join(",")
            ),
            "改用目标能力矩阵内的模式",
        ));
    }
    Ok(())
}

pub struct Rr3Plan {
    pub target: Rr3Target,
    pub manifest: Rr3Manifest,
    pub checks: Vec<Rr3Check>,
    pub signing: Option<String>,
    pub mode: String,
    pub steps: Vec<Value>,
}

fn rr3_plan_wr(c: &Rr3Check, art: &Rr3Artifact) -> String {
    let off = art
        .offset
        .map(|o| format!(" offset=0x{o:x}"))
        .unwrap_or_default();
    format!(
        "{} kind={} {}B{off} sha={}",
        c.name, art.kind, c.size, c.sha256
    )
}

fn rr3_plan_find<'a>(
    m: &'a Rr3Manifest,
    checks: &'a [Rr3Check],
    kind: &str,
) -> Option<(&'a Rr3Check, &'a Rr3Artifact)> {
    checks
        .iter()
        .zip(m.artifacts.iter())
        .find(|(_, a)| a.kind == kind)
}

fn rr3_plan_list<'a>(
    m: &'a Rr3Manifest,
    checks: &'a [Rr3Check],
    kinds: &[&str],
) -> Vec<(&'a Rr3Check, &'a Rr3Artifact)> {
    checks
        .iter()
        .zip(m.artifacts.iter())
        .filter(|(_, a)| kinds.contains(&a.kind.as_str()))
        .collect()
}

fn rr3_plan_vboot(t: &Rr3Target) -> String {
    format!(
        "markers={} baud={} timeout_s=90",
        t.verify_boot, t.verify_baud
    )
}

fn rr3_plan_esp_list<'a>(
    m: &'a Rr3Manifest,
    checks: &'a [Rr3Check],
    mode: &str,
) -> Vec<(&'a Rr3Check, &'a Rr3Artifact)> {
    if mode == "full" {
        if let Some(x) = rr3_plan_find(m, checks, "merged") {
            return vec![x];
        }
        return checks
            .iter()
            .zip(m.artifacts.iter())
            .filter(|(_, a)| a.kind != "merged")
            .collect();
    }
    let apps = rr3_plan_list(m, checks, &["app"]);
    if apps.is_empty() {
        rr3_plan_list(m, checks, &["flash-bin"])
    } else {
        apps
    }
}

fn rr3_plan_esp(
    t: &Rr3Target,
    m: &Rr3Manifest,
    checks: &[Rr3Check],
    mode: &str,
    push: &mut impl FnMut(&str, String),
) {
    if mode == "erase" {
        push("erase", format!("esptool erase_flash（{}）", t.id));
        return;
    }
    if mode == "preserve-nvs" {
        push("preserve", "保留 NVS：仅写 app 分区，不触碰 NVS 区".into());
    }
    let list = rr3_plan_esp_list(m, checks, mode);
    if list.is_empty() {
        push("write", format!("模式 {mode} 无可用烧录制品（烧录将拒）"));
    }
    for (c, a) in list {
        push(
            "write",
            format!("esptool write_flash {}", rr3_plan_wr(c, a)),
        );
    }
    push("verify-boot", rr3_plan_vboot(t));
}

fn rr3_plan_rk(
    t: &Rr3Target,
    m: &Rr3Manifest,
    checks: &[Rr3Check],
    mode: &str,
    push: &mut impl FnMut(&str, String),
) {
    match rr3_plan_find(m, checks, "loader") {
        Some((c, _)) => push(
            "db",
            format!("maskrom 才下载 loader（{}；loader 模式跳过）", c.name),
        ),
        None => push(
            "db",
            "缺 loader 制品（maskrom 将拒写；loader 模式跳过）".into(),
        ),
    }
    if mode == "erase" {
        push("erase", format!("rkdeveloptool ef 擦除整片（{}）", t.id));
    } else {
        match rr3_plan_find(m, checks, "merged") {
            Some((c, a)) => push("write", format!("rkdeveloptool wl 0 {}", rr3_plan_wr(c, a))),
            None => push("write", "缺 merged 整盘制品（烧录将拒）".into()),
        }
    }
    push("reset", "rkdeveloptool rd 复位".into());
    if mode != "erase" {
        push("verify-boot", rr3_plan_vboot(t));
    }
}

fn rr3_plan_block(
    t: &Rr3Target,
    m: &Rr3Manifest,
    checks: &[Rr3Check],
    mode: &str,
    push: &mut impl FnMut(&str, String),
) {
    if mode == "erase" {
        push("erase", format!("整盘清零并读回校验（{}）", t.id));
        return;
    }
    match rr3_plan_find(m, checks, "merged") {
        Some((c, a)) => push(
            "write",
            format!("块设备 offset=0 写入并读回校验 {}", rr3_plan_wr(c, a)),
        ),
        None => push("write", "缺 merged 整盘制品（烧录将拒）".into()),
    }
    push("verify-boot", rr3_plan_vboot(t));
}

fn rr3_plan_steps(
    target: &Rr3Target,
    m: &Rr3Manifest,
    checks: &[Rr3Check],
    mode: &str,
) -> Vec<Value> {
    let mut steps = Vec::new();
    let mut order = 1u32;
    let mut push = |action: &str, detail: String| {
        steps.push(json!({"order": order, "action": action, "detail": detail}));
        order += 1;
    };
    match target.family.as_str() {
        "esp32" => rr3_plan_esp(target, m, checks, mode, &mut push),
        "rockchip" => rr3_plan_rk(target, m, checks, mode, &mut push),
        "block" => rr3_plan_block(target, m, checks, mode, &mut push),
        "host" => push(
            "install",
            format!(
                "host-distro 生命周期统一：flash=install=安装/升级/失败自动回滚（{}）",
                target.id
            ),
        ),
        other => push(
            "unsupported",
            format!("目标 {} 不支持 flash 族 {other}", target.id),
        ),
    }
    steps
}

pub(crate) fn rr3_plan_make(a: &Rr3Args) -> Result<Rr3Plan, Rr3Err> {
    let id = a.req("--target")?;
    let artifact = a.req("--artifact")?;
    let mode = a.val("--mode").unwrap_or("full");
    let target = rr3_target_find(id)?;
    let (manifest, checks, signing) = rr3_plan_load(a, artifact, &target, mode)?;
    let steps = rr3_plan_steps(&target, &manifest, &checks, mode);
    Ok(Rr3Plan {
        target,
        manifest,
        checks,
        signing,
        mode: mode.to_string(),
        steps,
    })
}

fn rr3_plan_load(
    a: &Rr3Args,
    artifact: &str,
    target: &Rr3Target,
    mode: &str,
) -> Result<(Rr3Manifest, Vec<Rr3Check>, Option<String>), Rr3Err> {
    let manifest = rr3_manifest_load(Path::new(artifact))?;
    rr3_plan_match(target, &manifest, mode)?;
    let (checks, signing) = rr3_manifest_verify(
        &manifest,
        a.has("--insecure-skip-verify"),
        a.val("--pubkey"),
    )?;
    rr3_plan_part(target, &manifest, mode)?;
    Ok((manifest, checks, signing))
}

pub(super) fn rr3_plan_json(p: &Rr3Plan, cmd: &str) -> Value {
    json!({
        "ok": true,
        "command": cmd,
        "target": p.target.id,
        "manifest_target": p.manifest.target,
        "version": p.manifest.version,
        "mode": p.mode,
        "signing": p.signing,
        "artifacts": super::rr3_checks_json(&p.checks),
        "steps": p.steps,
    })
}
