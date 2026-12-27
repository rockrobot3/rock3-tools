// SPDX-License-Identifier: Apache-2.0
//! 计划前校验（S43）：目标/模式匹配与 ESP 分区表一致性门，以及烧录计划构造。

use std::path::Path;

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_TARGET};
use crate::manifest::{rr3_manifest_load, Rr3Manifest};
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
    if mode == "preserve-nvs" {
        push("backup", format!("backup={} 到宿主备份目录", target.backup));
    }
    if mode == "full" || mode == "erase" {
        push("erase", format!("按目标 {} 擦除/清分区表", target.id));
    }
    if mode != "erase" {
        for (c, art) in checks.iter().zip(m.artifacts.iter()) {
            let off = art
                .offset
                .map(|o| format!(" offset=0x{o:x}"))
                .unwrap_or_default();
            push(
                "write",
                format!(
                    "{} kind={} {}B{off} sha={}",
                    c.name, art.kind, c.size, c.sha256
                ),
            );
        }
        push(
            "verify-boot",
            format!(
                "markers={} baud={} timeout_s={}",
                target.verify_boot, target.verify_baud, 90
            ),
        );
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
