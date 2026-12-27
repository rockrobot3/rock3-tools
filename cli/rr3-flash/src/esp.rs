// SPDX-License-Identifier: Apache-2.0
//! ESP32 classic/S3 烧录适配（S43-1/2）：esptool 参数装配、模式/制品校验与执行。
//! 真实写设备必须 `--yes` 且显式/自动探测串口；工具路径可由 `RR3_ESPTOOL` 覆盖
//! （非 UTF-8 点名拒，不回落缺省工具）。

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::cmds::Rr3Plan;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_MANIFEST, RR3_TARGET, RR3_USAGE};
use crate::hold::{rr3_hold_open, Rr3Hold};
use crate::manifest::{Rr3Artifact, Rr3Manifest};

const CHIPS: [(&str, &str); 2] = [("esp32-classic", "esp32"), ("esp32-s3", "esp32s3")];

#[derive(Debug)]
pub struct Rr3EspOut {
    pub action: String,
    pub chip: String,
    pub port: String,
    pub count: usize,
    pub tool: String,
}

pub fn rr3_esp_tool() -> Result<String, Rr3Err> {
    crate::env::rr3_tool_of("RR3_ESPTOOL", "esptool")
}

pub(crate) fn rr3_esp_chip(target: &str) -> Result<&'static str, Rr3Err> {
    CHIPS
        .iter()
        .find(|(id, _)| *id == target)
        .map(|(_, chip)| *chip)
        .ok_or_else(|| {
            rr3_err(
                RR3_TARGET,
                format!("非 ESP 目标: {target}"),
                "ESP 适配器只接受 esp32-classic/esp32-s3",
            )
        })
}

pub(crate) fn rr3_art_path(m: &Rr3Manifest, art: &Rr3Artifact) -> PathBuf {
    let p = PathBuf::from(&art.path);
    if p.is_absolute() {
        p
    } else {
        m.dir.join(p)
    }
}

fn rr3_esp_off(a: &Rr3Artifact, allow_none: bool, app_mode: bool) -> Result<u64, Rr3Err> {
    let Some(o) = a.offset else {
        return if allow_none {
            Ok(0)
        } else {
            Err(rr3_err(
                RR3_MANIFEST,
                format!(
                    "制品 {}（kind={}）缺 offset，禁止缺省写 0x0",
                    a.name, a.kind
                ),
                "在清单 artifacts 中声明 offset 并重新签名",
            ))
        };
    };
    let app = app_mode | (a.kind == "app");
    if app && o == 0 {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("app 制品 {} offset 不得为 0x0（会覆盖 bootloader）", a.name),
            "在清单 artifacts 中声明 app 分区偏移并重新签名",
        ));
    }
    Ok(o)
}

/// 单件制品持有（S49-448）：同 fd 核摘要/尺寸后交 `/proc/self/fd/N` 给 esptool。
fn rr3_esp_hold(
    m: &Rr3Manifest,
    a: &Rr3Artifact,
    allow_none: bool,
    app: bool,
) -> Result<(u64, Rr3Hold), Rr3Err> {
    let p = rr3_art_path(m, a);
    let h = rr3_hold_open(&p, a, "制品")?;
    Ok((rr3_esp_off(a, allow_none, app)?, h))
}

fn rr3_esp_app(mode: &str) -> bool {
    matches!(mode, "app-only" | "preserve-nvs")
}

fn rr3_esp_list<'a>(m: &'a Rr3Manifest, mode: &str) -> Vec<&'a Rr3Artifact> {
    if mode == "full" {
        let merged = m.artifacts.iter().find(|a| a.kind == "merged");
        return merged
            .map(|a| vec![a])
            .unwrap_or_else(|| m.artifacts.iter().filter(|a| a.kind != "merged").collect());
    }
    if rr3_esp_app(mode) {
        let apps: Vec<&Rr3Artifact> = m.artifacts.iter().filter(|a| a.kind == "app").collect();
        return if apps.is_empty() {
            m.artifacts
                .iter()
                .filter(|a| a.kind == "flash-bin")
                .collect()
        } else {
            apps
        };
    }
    Vec::new()
}

fn rr3_esp_pairs(m: &Rr3Manifest, mode: &str) -> Result<Vec<(u64, Rr3Hold)>, Rr3Err> {
    if mode == "erase" {
        return Ok(Vec::new());
    }
    let list = rr3_esp_list(m, mode);
    if list.is_empty() {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("模式 {mode} 无可用烧录制品"),
            "检查清单 artifacts 的 kind/offset 与请求模式",
        ));
    }
    let merged = mode == "full" && list.len() == 1 && list[0].kind == "merged";
    let app = rr3_esp_app(mode);
    list.into_iter()
        .map(|a| rr3_esp_hold(m, a, merged, app))
        .collect()
}

fn rr3_esp_pick(cands: &[&str], exists: impl Fn(&str) -> bool) -> Result<String, Rr3Err> {
    let mut hit = cands.iter().copied().filter(|c| exists(c));
    let Some(first) = hit.next() else {
        return Err(rr3_err(
            RR3_TARGET,
            "未探测到 ESP 串口设备",
            "连接开发板或显式传 --port <dev>",
        ));
    };
    let rest: Vec<&str> = hit.collect();
    if rest.is_empty() {
        return Ok(first.to_string());
    }
    let mut all = vec![first];
    all.extend(rest);
    Err(rr3_err(
        RR3_TARGET,
        format!(
            "发现 {} 个候选串口（{}），拒绝猜测写盘",
            all.len(),
            all.join("/")
        ),
        "拔掉无关串口设备，或显式传 --port <dev> 指定目标",
    ))
}

pub(crate) fn rr3_esp_dev_ok(path: &str) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata(path).is_ok_and(|m| m.file_type().is_char_device())
}

pub(crate) fn rr3_esp_port(a: &Rr3Args) -> Result<String, Rr3Err> {
    let Some(p) = a.val("--port").filter(|p| !matches!(*p, "" | "auto")) else {
        let cands = ["/dev/ttyUSB0", "/dev/ttyACM0", "/dev/ttyUSB1"];
        return rr3_esp_pick(&cands, rr3_esp_dev_ok);
    };
    if p.starts_with('-') {
        return Err(rr3_err(
            RR3_USAGE,
            format!("串口路径非法（不得以 - 开头）: {p}"),
            "传 --port /dev/ttyUSB0 等字符设备节点",
        ));
    }
    Ok(p.to_string())
}

fn rr3_esp_action(mode: &str) -> &'static str {
    if mode == "erase" {
        "erase_flash"
    } else {
        "write_flash"
    }
}

pub(crate) fn rr3_esp_head(chip: &str, port: &str, action: &str) -> Vec<String> {
    vec![
        "--chip".to_string(),
        chip.to_string(),
        "--port".to_string(),
        port.to_string(),
        "--baud".to_string(),
        "460800".to_string(),
        action.to_string(),
    ]
}

fn rr3_esp_args(chip: &str, port: &str, action: &str, pairs: &[(u64, Rr3Hold)]) -> Vec<String> {
    let mut args = rr3_esp_head(chip, port, action);
    for (off, h) in pairs {
        args.push(format!("0x{off:x}"));
        args.push(h.arg.clone());
    }
    args
}

pub(crate) fn rr3_esp_run(tool: &str, args: &[String]) -> Result<(), Rr3Err> {
    let out = Command::new(tool).args(args).output().map_err(|e| {
        rr3_err(
            RR3_TARGET,
            format!("无法启动 {tool}: {e}"),
            "安装 esptool 或使用 flasher 容器",
        )
    })?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let tail: Vec<&str> = err.lines().rev().take(3).collect();
    Err(rr3_err(
        RR3_FLASH,
        format!(
            "{tool} 退出 {:?}: {}",
            out.status.code(),
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        ),
        "检查串口权限/连接/芯片与镜像后重试；保留现场",
    ))
}

fn rr3_esp_out(chip: &str, port: String, action: &str, count: usize, tool: &str) -> Rr3EspOut {
    Rr3EspOut {
        action: action.to_string(),
        chip: chip.to_string(),
        port,
        count,
        tool: tool.to_string(),
    }
}

pub fn rr3_esp_flash_with(tool: &str, p: &Rr3Plan, a: &Rr3Args) -> Result<Rr3EspOut, Rr3Err> {
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "写设备需显式 --yes 确认（危险操作未确认即拒绝）",
            "先运行 --check-only 预检；确认目标后加 --yes",
        ));
    }
    let chip = rr3_esp_chip(&p.target.id)?;
    let port = rr3_esp_port(a)?;
    let pairs = rr3_esp_pairs(&p.manifest, &p.mode)?;
    let action = rr3_esp_action(&p.mode);
    let args = rr3_esp_args(chip, &port, action, &pairs);
    rr3_esp_run(tool, &args)?;
    Ok(rr3_esp_out(chip, port, action, pairs.len(), tool))
}

pub fn rr3_esp_json(out: &Rr3EspOut) -> Value {
    json!({
        "ok": true,
        "command": "flash",
        "adapter": "esp32",
        "tool": out.tool,
        "chip": out.chip,
        "port": out.port,
        "action": out.action,
        "artifacts": out.count,
    })
}

pub fn rr3_esp_text(out: &Rr3EspOut) -> String {
    format!(
        "烧录 PASS: adapter=esp32 chip={} port={} action={} artifacts={} tool={}",
        out.chip, out.port, out.action, out.count, out.tool
    )
}

#[cfg(test)]
mod tests;
