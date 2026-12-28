// SPDX-License-Identifier: Apache-2.0
//! 子命令实现（S42-1/2）：doctor/targets/verify/plan/flash 预检与显式能力边界。

use std::path::Path;

use serde_json::{json, Value};

mod block_cmd;
mod plan;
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
    std::env::split_paths(&path).any(|dir| rr3_exec_file(&dir.join(name)))
}

/// 可执行普通文件（有执行位才算真能跑，避免把不可执行的同名文件报成已就绪）。
pub(crate) fn rr3_exec_file(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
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
                    "verify_baud": t.verify_baud,
                    "maturity": t.maturity,
                    "commands": t.commands.iter().map(|(cmd, c)| (cmd.clone(), json!({
                        "status": c.status, "reason": c.reason
                    }))).collect::<serde_json::Map<String, Value>>(),
                })
            })
            .collect();
        return Ok(json!({"ok": true, "command": "targets", "targets": arr}).to_string());
    }
    let mut out =
        String::from("目标\t族\t芯片\t成熟度\t模式\t备份\t启动验证\t波特\t矩阵(支持/总)\n");
    for t in &list {
        let sup = t
            .commands
            .values()
            .filter(|c| c.status == "supported")
            .count();
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}/{}\n",
            t.id,
            t.family,
            t.chip,
            t.maturity,
            t.modes.join(","),
            t.backup,
            t.verify_boot,
            t.verify_baud,
            sup,
            t.commands.len()
        ));
    }
    Ok(out.trim_end().to_string())
}

pub(super) fn rr3_checks_json(checks: &[Rr3Check]) -> Vec<Value> {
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

use plan::rr3_plan_json;
pub(crate) use plan::{rr3_plan_make, Rr3Plan};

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
        return Ok(rr3_flash_preview(a, &p));
    }
    if p.target.family == "esp32" {
        return rr3_esp_flash_cmd(a, &p);
    }
    crate::rk::rr3_flash_dev(&p, a)
}

fn rr3_flash_preview(a: &Rr3Args, p: &Rr3Plan) -> String {
    if a.has("--json") {
        let mut v = rr3_plan_json(p, "flash");
        v["check_only"] = json!(true);
        return v.to_string();
    }
    format!(
        "预检 PASS（--check-only 未写设备）: target={} mode={} steps={}",
        p.target.id,
        p.mode,
        p.steps.len()
    )
}

fn rr3_esp_flash_cmd(a: &Rr3Args, p: &Rr3Plan) -> Result<String, Rr3Err> {
    let tool = crate::esp::rr3_esp_tool()?;
    let out = crate::esp::rr3_esp_flash_with(&tool, p, a)?;
    Ok(if a.has("--json") {
        crate::esp::rr3_esp_json(&out).to_string()
    } else {
        crate::esp::rr3_esp_text(&out)
    })
}

const RR3_VB_FAMILIES: [&str; 3] = ["esp32", "block", "rockchip"];

fn rr3_vb_family(family: &str) -> bool {
    RR3_VB_FAMILIES.contains(&family)
}

pub fn rr3_cmd_vboot(a: &Rr3Args) -> Result<String, Rr3Err> {
    let p = rr3_plan_make(a)?;
    if rr3_vb_family(&p.target.family) {
        return crate::boot::rr3_esp_vboot(&p, a);
    }
    rr3_cmd_other("verify-boot", a)
}

fn rr3_target_arg(a: &Rr3Args) -> Result<Rr3Target, Rr3Err> {
    let id = a.req("--target")?;
    rr3_target_find(id)
}

fn rr3_esp_bk(t: &Rr3Target, a: &Rr3Args) -> Result<String, Rr3Err> {
    let out = crate::backup::rr3_esp_backup_with(&crate::esp::rr3_esp_tool()?, t, a)?;
    Ok(crate::backup::rr3_bk_reply(a, &out))
}

fn rr3_esp_rec(t: &Rr3Target, a: &Rr3Args) -> Result<String, Rr3Err> {
    let out = crate::backup::rr3_esp_recover_with(&crate::esp::rr3_esp_tool()?, t, a)?;
    Ok(crate::backup::rr3_bk_reply(a, &out))
}

fn rr3_rk_bk(a: &Rr3Args) -> Result<String, Rr3Err> {
    let tool = crate::rk::rr3_rk_tool()?;
    crate::rk_bk::rr3_rk_backup_with(&tool, &crate::rk::RkUsbView::default(), a)
}

fn rr3_rk_rec(a: &Rr3Args) -> Result<String, Rr3Err> {
    let tool = crate::rk::rr3_rk_tool()?;
    crate::rk_bk::rr3_rk_recover_with(&tool, &crate::rk::RkUsbView::default(), a)
}

pub fn rr3_cmd_backup(a: &Rr3Args) -> Result<String, Rr3Err> {
    let t = rr3_target_arg(a)?;
    match t.family.as_str() {
        "esp32" => rr3_esp_bk(&t, a),
        "block" => crate::backup::rr3_blk_backup_with(&crate::block::Rr3SysView::default(), a),
        "rockchip" => rr3_rk_bk(a),
        "host" => crate::host_snap::rr3_host_backup(a),
        _ => rr3_cmd_other("backup", a),
    }
}

pub fn rr3_cmd_recover(a: &Rr3Args) -> Result<String, Rr3Err> {
    let t = rr3_target_arg(a)?;
    match t.family.as_str() {
        "esp32" => rr3_esp_rec(&t, a),
        "block" => crate::blk::rr3_blk_recover_with(&crate::block::Rr3SysView::default(), a),
        "rockchip" => rr3_rk_rec(a),
        "host" => crate::host_snap::rr3_host_recover(a),
        _ => rr3_cmd_other("recover", a),
    }
}

pub fn rr3_cmd_other(cmd: &str, a: &Rr3Args) -> Result<String, Rr3Err> {
    let target = a.req("--target").ok();
    let detail = target.and_then(|id| rr3_target_find(id).ok()).map_or_else(
        || "未解析目标".to_string(),
        |t| {
            let cell = t.commands.get(cmd).map_or("矩阵未登记".to_string(), |c| {
                format!("status={} reason={}", c.status, c.reason)
            });
            format!("target={} {cell}", t.id)
        },
    );
    Err(rr3_err(
        RR3_UNSUPPORTED,
        format!("命令 {cmd} 适配器未提供（{detail}），未执行任何设备操作"),
        "运行 `rr3-flash targets --json` 查看能力矩阵与可用命令",
    ))
}
