// SPDX-License-Identifier: Apache-2.0
//! 子命令实现（S42-1/2）：doctor/targets/verify/plan/flash 预检与显式能力边界。

use std::path::Path;

use serde_json::{json, Value};

mod block_cmd;
pub use block_cmd::rr3_cmd_block;

use crate::args::Rr3Args;
use crate::err::{
    rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_MANIFEST, RR3_OK, RR3_PERMISSION, RR3_TARGET,
    RR3_UNSUPPORTED, RR3_USAGE, RR3_VERIFY_BOOT,
};
use crate::manifest::{rr3_manifest_load, Rr3Manifest};
use crate::targets::{rr3_contract_doc, rr3_target_find, rr3_targets, rr3_tools_req, Rr3Target};
use crate::verify::{rr3_manifest_verify, Rr3Check};

fn rr3_have_tool(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if p.is_file() {
            return true;
        }
    }
    false
}

fn rr3_missing(req: &[String]) -> Vec<String> {
    req.iter().filter(|t| !rr3_have_tool(t)).cloned().collect()
}

fn rr3_doctor_json(
    cv: &str,
    targets: &[Rr3Target],
    req: &[String],
    opt: &[String],
    present: &[String],
    missing: &[String],
) -> String {
    json!({
        "ok": true,
        "command": "doctor",
        "flasher_version": env!("CARGO_PKG_VERSION"),
        "contract_version": cv,
        "targets": targets.iter().map(|t| &t.id).collect::<Vec<_>>(),
        "tools_required": req,
        "tools_optional": opt,
        "tools_present": present,
        "tools_missing": missing,
        "exit_codes": {
            "ok": RR3_OK, "usage": RR3_USAGE, "manifest": RR3_MANIFEST,
            "integrity": RR3_INTEGRITY, "target": RR3_TARGET, "flash": RR3_FLASH,
            "verify_boot": RR3_VERIFY_BOOT, "permission": RR3_PERMISSION,
            "unsupported": RR3_UNSUPPORTED,
        },
        "container_hint": "缺工具时使用 ci/platform/flash-toolchain.sh 构建容器；或安装对应平台工具链",
    })
    .to_string()
}

fn rr3_doctor_text(
    cv: &str,
    targets: &[Rr3Target],
    present: &[String],
    missing: &[String],
    opt: &[String],
) -> String {
    let join = |v: &[String]| {
        if v.is_empty() {
            "(无)".to_string()
        } else {
            v.join(",")
        }
    };
    format!(
        "rr3-flash {} / 契约 {cv}\n目标: {}\n必需工具已就绪: {}\n缺失工具: {}\n可选工具: {}\n提示: 缺失时可用 ci/platform/flash-toolchain.sh 容器",
        env!("CARGO_PKG_VERSION"),
        targets
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>()
            .join(","),
        join(present),
        join(missing),
        opt.join(","),
    )
}

pub fn rr3_cmd_doctor(a: &Rr3Args) -> Result<String, Rr3Err> {
    let doc = rr3_contract_doc()?;
    let targets = rr3_targets()?;
    let (req, opt) = rr3_tools_req()?;
    let missing = rr3_missing(&req);
    let present: Vec<String> = req.iter().filter(|t| rr3_have_tool(t)).cloned().collect();
    let cv = doc
        .get("contract_version")
        .and_then(|v| v.as_str())
        .unwrap_or("?");
    if a.has("--json") {
        return Ok(rr3_doctor_json(
            cv, &targets, &req, &opt, &present, &missing,
        ));
    }
    Ok(rr3_doctor_text(cv, &targets, &present, &missing, &opt))
}

pub fn rr3_cmd_targets(a: &Rr3Args) -> Result<String, Rr3Err> {
    let list = rr3_targets()?;
    if a.has("--json") {
        let arr: Vec<Value> = list
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "family": t.family,
                    "chip": t.chip,
                    "modes": t.modes,
                    "backup": t.backup,
                    "verify_boot": t.verify_boot,
                    "status": t.status,
                })
            })
            .collect();
        return Ok(json!({"ok": true, "command": "targets", "targets": arr}).to_string());
    }
    let mut out = String::from("目标\t族\t芯片\t状态\t模式\t备份\t启动验证\n");
    for t in &list {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            t.id,
            t.family,
            t.chip,
            t.status,
            t.modes.join(","),
            t.backup,
            t.verify_boot
        ));
    }
    Ok(out.trim_end().to_string())
}

fn rr3_checks_json(checks: &[Rr3Check]) -> Vec<Value> {
    checks
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "path": c.path,
                "size": c.size,
                "sha256": c.sha256,
            })
        })
        .collect()
}

fn rr3_verify_text(m: &Rr3Manifest, checks: &[Rr3Check], sign: &Option<String>) -> String {
    let mut out = format!(
        "清单校验 PASS: target={} version={} artifacts={} signing={}",
        m.target,
        m.version,
        checks.len(),
        sign.as_deref().unwrap_or("none")
    );
    for c in checks {
        out.push_str(&format!("\n  {} {}B {}", c.name, c.size, c.sha256));
    }
    out
}

pub fn rr3_cmd_verify(a: &Rr3Args) -> Result<String, Rr3Err> {
    let path = a.req("--artifact")?;
    let m = rr3_manifest_load(Path::new(path))?;
    let (checks, sign) =
        rr3_manifest_verify(&m, a.has("--insecure-skip-verify"), a.val("--pubkey"))?;
    if a.has("--json") {
        return Ok(json!({
            "ok": true,
            "command": "verify",
            "manifest": path,
            "target": m.target,
            "version": m.version,
            "artifacts": rr3_checks_json(&checks),
            "signing": sign,
        })
        .to_string());
    }
    Ok(rr3_verify_text(&m, &checks, &sign))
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
            format!("markers={} timeout_s={}", target.verify_boot, 90),
        );
    }
    steps
}

pub(crate) fn rr3_plan_make(a: &Rr3Args) -> Result<Rr3Plan, Rr3Err> {
    let id = a.req("--target")?;
    let artifact = a.req("--artifact")?;
    let mode = a.val("--mode").unwrap_or("full");
    let target = rr3_target_find(id)?;
    let manifest = rr3_manifest_load(Path::new(artifact))?;
    if manifest.target != target.id {
        return Err(rr3_err(
            RR3_TARGET,
            format!(
                "清单目标 {} 与 --target {} 不一致",
                manifest.target, target.id
            ),
            "使用与目标匹配的清单，禁止错板烧录",
        ));
    }
    if !target.modes.iter().any(|m| m == mode) {
        return Err(rr3_err(
            RR3_TARGET,
            format!(
                "目标 {} 不支持模式 {mode}（支持: {}）",
                target.id,
                target.modes.join(",")
            ),
            "改用目标能力矩阵内的模式",
        ));
    }
    let (checks, signing) = rr3_manifest_verify(
        &manifest,
        a.has("--insecure-skip-verify"),
        a.val("--pubkey"),
    )?;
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

fn rr3_plan_json(p: &Rr3Plan, cmd: &str) -> Value {
    json!({
        "ok": true,
        "command": cmd,
        "target": p.target.id,
        "manifest_target": p.manifest.target,
        "version": p.manifest.version,
        "mode": p.mode,
        "signing": p.signing,
        "artifacts": rr3_checks_json(&p.checks),
        "steps": p.steps,
    })
}

pub fn rr3_cmd_plan(a: &Rr3Args) -> Result<String, Rr3Err> {
    let p = rr3_plan_make(a)?;
    if a.has("--json") {
        return Ok(rr3_plan_json(&p, "plan").to_string());
    }
    let mut out = format!(
        "计划 OK: target={} version={} mode={} artifacts={} steps={}",
        p.target.id,
        p.manifest.version,
        p.mode,
        p.checks.len(),
        p.steps.len()
    );
    for s in &p.steps {
        out.push_str(&format!(
            "\n  {}. {} {}",
            s["order"], s["action"], s["detail"]
        ));
    }
    Ok(out)
}

pub fn rr3_cmd_flash(a: &Rr3Args) -> Result<String, Rr3Err> {
    let p = rr3_plan_make(a)?;
    if a.has("--check-only") {
        if a.has("--json") {
            let mut v = rr3_plan_json(&p, "flash");
            v["check_only"] = json!(true);
            return Ok(v.to_string());
        }
        return Ok(format!(
            "预检 PASS（--check-only 未写设备）: target={} mode={} steps={}",
            p.target.id,
            p.mode,
            p.steps.len()
        ));
    }
    if p.target.family == "esp32" {
        let tool = crate::esp::rr3_esp_tool();
        let out = crate::esp::rr3_esp_flash_with(&tool, &p, a)?;
        return Ok(if a.has("--json") {
            crate::esp::rr3_esp_json(&out).to_string()
        } else {
            crate::esp::rr3_esp_text(&out)
        });
    }
    rr3_flash_dev(&p, a)
}

fn rr3_flash_dev(p: &Rr3Plan, a: &Rr3Args) -> Result<String, Rr3Err> {
    if p.target.family == "block" {
        return crate::blk::rr3_blk_flash_with(&crate::block::Rr3SysView::default(), p, a);
    }
    if rr3_is_rk(&p.target.family) {
        let tool = crate::rk::rr3_rk_tool();
        return crate::rk::rr3_rk_flash_with(&tool, &crate::rk::RkUsbView::default(), p, a);
    }
    Err(rr3_err(
        RR3_UNSUPPORTED,
        format!(
            "目标 {} 烧录适配器尚未落地（status={}），未写任何设备",
            p.target.id, p.target.status
        ),
        "当前可用 --check-only 完成预检；烧录适配器由 S43-S46 落地后启用",
    ))
}

fn rr3_is_rk(family: &str) -> bool {
    family == "rockchip"
}

fn rr3_vb_family(family: &str) -> bool {
    family == "esp32" || family == "block"
}

pub fn rr3_cmd_vboot(a: &Rr3Args) -> Result<String, Rr3Err> {
    let p = rr3_plan_make(a)?;
    if rr3_vb_family(&p.target.family) {
        return crate::boot::rr3_esp_vboot(&p, a);
    }
    rr3_cmd_other("verify-boot", a)
}

pub fn rr3_cmd_backup(a: &Rr3Args) -> Result<String, Rr3Err> {
    let t = rr3_target_find(a.req("--target")?)?;
    if t.family == "esp32" {
        let out = crate::backup::rr3_esp_backup_with(&crate::esp::rr3_esp_tool(), &t, a)?;
        return Ok(crate::backup::rr3_bk_reply(a, &out));
    }
    rr3_cmd_other("backup", a)
}

pub fn rr3_cmd_recover(a: &Rr3Args) -> Result<String, Rr3Err> {
    let t = rr3_target_find(a.req("--target")?)?;
    if t.family == "esp32" {
        let out = crate::backup::rr3_esp_recover_with(&crate::esp::rr3_esp_tool(), &t, a)?;
        return Ok(crate::backup::rr3_bk_reply(a, &out));
    }
    rr3_cmd_other("recover", a)
}

pub fn rr3_cmd_other(cmd: &str, _a: &Rr3Args) -> Result<String, Rr3Err> {
    Err(rr3_err(
        RR3_UNSUPPORTED,
        format!("命令 {cmd} 的适配器尚未落地（S43-S46），未执行任何设备操作"),
        "当前可用 doctor/targets/verify/plan/flash --check-only；适配器落地后启用",
    ))
}
