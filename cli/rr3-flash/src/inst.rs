// SPDX-License-Identifier: Apache-2.0
//! host distro 安装适配（S42-5）：包装既有 install-bundle.sh 的预检/原子换树/回滚。
//! 仅接受 host 族目标；写装机树需显式 `--yes`，`--check-only` 只读预检。

use std::path::Path;
use std::process::Command;

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_TARGET, RR3_USAGE};

pub fn rr3_inst_sh() -> Result<String, Rr3Err> {
    crate::env::rr3_tool_of("RR3_INSTALL_SH", "rock3-tools/deploy/install-bundle.sh")
}

fn rr3_inst_target(a: &Rr3Args) -> Result<String, Rr3Err> {
    let Some(id) = a.val("--target") else {
        return Err(rr3_err(
            RR3_USAGE,
            "缺少必需参数 --target",
            "host distro 安装传 --target host-distro",
        ));
    };
    let Ok(t) = crate::targets::rr3_target_find(id) else {
        return Err(rr3_err(
            RR3_TARGET,
            format!("未知目标 {id}"),
            "运行 `rr3-flash targets` 查看支持目标",
        ));
    };
    if t.family != "host" {
        return Err(rr3_err(
            RR3_TARGET,
            format!(
                "目标 {} 非 host 族，install-distro 只用于 host-distro",
                t.id
            ),
            "块设备/固件目标请用 flash/recover",
        ));
    }
    Ok(t.id)
}

fn rr3_inst_confirm(a: &Rr3Args) -> Result<(), Rr3Err> {
    if a.has("--check-only") {
        return Ok(());
    }
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "安装 distro 需显式 --yes 确认（会停机并换装机树）",
            "先跑 --check-only 预检；确认后加 --yes",
        ));
    }
    Ok(())
}

fn rr3_inst_argv(a: &Rr3Args) -> Result<Vec<String>, Rr3Err> {
    let Some(bundle) = a.val("--bundle") else {
        return Err(rr3_err(
            RR3_USAGE,
            "缺少必需参数 --bundle",
            "传部署包路径 rockrobot3-distro-<ver>-<arch>.tar.gz",
        ));
    };
    if !Path::new(bundle).is_file() {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("部署包不存在: {bundle}"),
            "核对 --bundle 路径与下载完整性",
        ));
    }
    let mut argv: Vec<String> = a
        .has("--check-only")
        .then(|| "--check-only".to_string())
        .into_iter()
        .collect();
    argv.push(bundle.to_string());
    argv.extend(a.val("--root").map(str::to_string));
    Ok(argv)
}

fn rr3_inst_exec(sh: &str, argv: &[String]) -> Result<String, Rr3Err> {
    if !Path::new(sh).is_file() {
        return Err(rr3_err(
            RR3_FLASH,
            format!("安装脚本不存在: {sh}"),
            "在仓根运行或设置 RR3_INSTALL_SH",
        ));
    }
    let Ok(out) = Command::new("bash").arg(sh).args(argv).output() else {
        return Err(rr3_err(RR3_FLASH, "无法启动安装脚本", "确认 bash 可用"));
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(rr3_err(
            RR3_FLASH,
            format!(
                "install-bundle 退出 {:?}: {}",
                out.status.code(),
                err.trim()
            ),
            "查看安装脚本 FAIL 行与日志；换树失败会自动回滚",
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn rr3_inst_cmd(a: &Rr3Args) -> &str {
    a.cmd.as_deref().unwrap_or("install-distro")
}

fn rr3_inst_json(target: &str, sh: &str, a: &Rr3Args, out: &str) -> String {
    json!({
        "ok": true, "command": rr3_inst_cmd(a), "target": target,
        "installer": sh, "check_only": a.has("--check-only"), "output": out.trim(),
    })
    .to_string()
}

fn rr3_inst_text(target: &str, sh: &str, a: &Rr3Args, out: &str) -> String {
    let head = if a.has("--check-only") {
        "安装预检 PASS"
    } else {
        "安装 PASS"
    };
    format!("{head}: target={target} installer={sh}\n{}", out.trim())
}

pub fn rr3_cmd_install(a: &Rr3Args) -> Result<String, Rr3Err> {
    let target = rr3_inst_target(a)?;
    rr3_inst_confirm(a)?;
    let argv = rr3_inst_argv(a)?;
    let sh = rr3_inst_sh()?;
    let out = rr3_inst_exec(&sh, &argv)?;
    if a.has("--json") {
        return Ok(rr3_inst_json(&target, &sh, a, &out));
    }
    Ok(rr3_inst_text(&target, &sh, a, &out))
}

#[cfg(test)]
mod tests;
