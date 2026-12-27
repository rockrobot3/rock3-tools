// SPDX-License-Identifier: Apache-2.0
//! RK3566 maskrom 适配（S44-2）：USB 设备探测/单设备锁/工具命令封装。
//! 只接受 Rockchip VID 2207 的 maskrom/loader PID；多设备拒绝猜测写盘。

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

use crate::args::Rr3Args;
use crate::cmds::Rr3Plan;
use crate::err::{
    rr3_err, Rr3Err, RR3_FLASH, RR3_MANIFEST, RR3_TARGET, RR3_UNSUPPORTED, RR3_USAGE,
};
use crate::esp::rr3_art_path;
use crate::manifest::{rr3_open_art, Rr3Manifest};

const ROCKCHIP_VID: &str = "2207";
const ROCKCHIP_PIDS: [&str; 2] = ["330c", "350a"];

pub struct RkUsbView {
    pub root: PathBuf,
}

impl Default for RkUsbView {
    fn default() -> Self {
        Self {
            root: PathBuf::from("/sys/bus/usb/devices"),
        }
    }
}

#[derive(Clone)]
pub struct Rr3RkDev {
    pub bus: String,
    pub addr: String,
    pub pid: String,
    pub kind: &'static str,
}

pub fn rr3_rk_tool() -> Result<String, Rr3Err> {
    crate::env::rr3_tool_of("RR3_RKDEV", "rkdeveloptool")
}

fn rr3_rk_vid_ok(vid: &str) -> bool {
    vid == ROCKCHIP_VID
}

fn rr3_rk_pid_ok(pid: &str) -> bool {
    ROCKCHIP_PIDS.contains(&pid)
}

fn rr3_rk_tag(dev: &Rr3RkDev) -> String {
    format!("usb:{}:{}", dev.bus, dev.addr)
}

fn rr3_rk_read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
}

fn rr3_rk_kind(dir: &Path) -> Result<&'static str, String> {
    let raw = rr3_rk_read(&dir.join("bcdUSB")).ok_or_else(|| {
        format!(
            "Rockchip 设备 {} 缺 bcdUSB（无法判 maskrom/loader，拒绝猜测）",
            dir.display()
        )
    })?;
    let odd = raw
        .rsplit('.')
        .next()
        .and_then(|s| s.chars().last())
        .filter(|c| c.is_ascii_digit());
    match odd {
        Some('1' | '3' | '5' | '7' | '9') => Ok("loader"),
        Some(_) => Ok("maskrom"),
        None => Err(format!("bcdUSB 值非法 {raw:?}（{}）", dir.display())),
    }
}

fn rr3_rk_one(dir: &Path) -> Result<Option<Rr3RkDev>, String> {
    let Some(vid) = rr3_rk_read(&dir.join("idVendor")) else {
        return Ok(None);
    };
    let Some(pid) = rr3_rk_read(&dir.join("idProduct")) else {
        return Ok(None);
    };
    if [rr3_rk_vid_ok(&vid), rr3_rk_pid_ok(&pid)]
        .iter()
        .any(|ok| !ok)
    {
        return Ok(None);
    }
    let kind = rr3_rk_kind(dir)?;
    let bus = rr3_rk_read(&dir.join("busnum"))
        .ok_or_else(|| format!("Rockchip 设备 {} 缺 busnum", dir.display()))?;
    let addr = rr3_rk_read(&dir.join("devnum"))
        .ok_or_else(|| format!("Rockchip 设备 {} 缺 devnum", dir.display()))?;
    Ok(Some(Rr3RkDev {
        bus,
        addr,
        pid,
        kind,
    }))
}

/// 扫描 Rockchip USB 设备：目录不可读或条目读错点名返回 Err（不得折成空表
/// 让上层误报"未发现设备"）。
pub fn rr3_rk_scan(view: &RkUsbView) -> Result<Vec<Rr3RkDev>, String> {
    let rd = std::fs::read_dir(&view.root);
    let Ok(rd) = rd else {
        let why = rd.err().map(|e| e.to_string()).unwrap_or_default();
        return Err(format!(
            "读 USB 设备目录 {} 失败: {why}",
            view.root.display()
        ));
    };
    let entries = rd.collect::<Result<Vec<_>, _>>();
    let Ok(entries) = entries else {
        let why = entries.err().map(|e| e.to_string()).unwrap_or_default();
        return Err(format!(
            "读 USB 设备目录 {} 条目失败: {why}",
            view.root.display()
        ));
    };
    let mut out = Vec::new();
    for e in entries {
        let item = rr3_rk_one(&e.path()).map_err(|why| format!("USB 设备条目异常: {why}"))?;
        if let Some(d) = item {
            out.push(d);
        }
    }
    Ok(out)
}

pub fn rr3_rk_pick(view: &RkUsbView) -> Result<Rr3RkDev, Rr3Err> {
    let scanned = rr3_rk_scan(view);
    let Ok(mut devs) = scanned else {
        let why = scanned.err().unwrap_or_default();
        return Err(rr3_err(
            RR3_TARGET,
            format!("扫描 Rockchip 设备失败: {why}"),
            "检查 USB sysfs 目录可读性与 udev 权限",
        ));
    };
    if devs.is_empty() {
        return Err(rr3_err(
            RR3_TARGET,
            "未发现 Rockchip maskrom/loader 设备",
            "确认板卡处于 maskrom/loader 模式、USB 线连接与 udev 权限",
        ));
    }
    if devs.len() > 1 {
        return Err(rr3_err(
            RR3_TARGET,
            format!("发现 {} 个 Rockchip 设备，拒绝猜测写盘", devs.len()),
            "只保留一块处于 maskrom/loader 模式的板卡后重试",
        ));
    }
    Ok(devs.remove(0))
}

fn rr3_rk_one_art(m: &Rr3Manifest, kind: &str) -> Option<PathBuf> {
    m.artifacts
        .iter()
        .find(|a| a.kind == kind)
        .map(|a| rr3_art_path(m, a))
}

/// 制品同 fd 普通文件形制门（符号链接/FIFO/设备拒，防读穿与阻塞）。
fn rr3_rk_gate(p: &Path, what: &str) -> Result<(), Rr3Err> {
    rr3_open_art(p, crate::err::RR3_INTEGRITY, what, "重新拉取制品").map(|_| ())
}

fn rr3_rk_art(m: &Rr3Manifest) -> Result<(PathBuf, Option<PathBuf>), Rr3Err> {
    let Some(img) = rr3_rk_one_art(m, "merged") else {
        let kinds: Vec<&str> = m.artifacts.iter().map(|a| a.kind.as_str()).collect();
        return Err(rr3_err(
            RR3_MANIFEST,
            format!(
                "清单无 RK 磁盘镜像制品（kind=merged；现有: {}）",
                kinds.join(",")
            ),
            "maskrom 整盘烧录只接受 kind=merged 镜像；distro-bundle 请走安装路径，禁止写入板卡",
        ));
    };
    let loader = rr3_rk_one_art(m, "loader");
    rr3_rk_gate(&img, "RK 镜像")?;
    if let Some(ld) = &loader {
        rr3_rk_gate(ld, "RK loader")?;
    }
    Ok((img, loader))
}

fn rr3_rk_exec(tool: &str, args: &[String]) -> Result<std::process::Output, Rr3Err> {
    for attempt in 0..5 {
        match Command::new(tool).args(args).output() {
            Ok(out) => return Ok(out),
            Err(e) if attempt < 4 && e.raw_os_error() == Some(26) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => {
                return Err(rr3_err(
                    RR3_TARGET,
                    format!("无法启动 {tool}: {e}"),
                    "安装 rkdeveloptool 或使用 flasher 容器",
                ));
            }
        }
    }
    Err(rr3_err(
        RR3_TARGET,
        format!("无法启动 {tool}: 可执行文件持续忙"),
        "检查是否有并发写入或安装进程占用该工具",
    ))
}

pub(crate) fn rr3_rk_run(tool: &str, args: &[String]) -> Result<(), Rr3Err> {
    let out = rr3_rk_exec(tool, args)?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(rr3_err(
        RR3_FLASH,
        format!("{tool} 退出 {:?}: {}", out.status.code(), err.trim()),
        "检查 maskrom 状态/USB 权限/loader 后重试",
    ))
}

fn rr3_rk_reply(a: &Rr3Args, dev: &Rr3RkDev, action: &str, img: &Path) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "flash", "adapter": "rkdeveloptool",
            "device": rr3_rk_tag(dev),
            "pid": dev.pid, "kind": dev.kind, "action": action, "image": img,
        })
        .to_string()
    } else {
        format!(
            "烧录 PASS: adapter=rkdeveloptool device=usb:{}:{} kind={} action={action} image={}",
            dev.bus,
            dev.addr,
            dev.kind,
            img.display()
        )
    }
}

fn rr3_rk_erase_reply(a: &Rr3Args, dev: &Rr3RkDev) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "flash", "adapter": "rkdeveloptool",
            "device": rr3_rk_tag(dev), "pid": dev.pid, "kind": dev.kind, "action": "erase",
        })
        .to_string()
    } else {
        format!(
            "擦除 PASS: adapter=rkdeveloptool device={} kind={} action=erase",
            rr3_rk_tag(dev),
            dev.kind
        )
    }
}

fn rr3_rk_loader(m: &Rr3Manifest) -> Result<PathBuf, Rr3Err> {
    let Some(ld) = rr3_rk_one_art(m, "loader") else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "RK 清单缺少 loader 制品",
            "maskrom 模式需先 db 下载 loader 才能写盘/擦除",
        ));
    };
    rr3_rk_gate(&ld, "RK loader")?;
    Ok(ld)
}

fn rr3_rk_db(
    tool: &str,
    m: &Rr3Manifest,
    kind: &str,
    loader: Option<PathBuf>,
) -> Result<(), Rr3Err> {
    if kind != "maskrom" {
        return Ok(());
    }
    let ld = match loader {
        Some(ld) => ld,
        None => rr3_rk_loader(m)?,
    };
    rr3_rk_run(tool, &["db".into(), ld.to_string_lossy().to_string()])
}

fn rr3_rk_do_erase(tool: &str, m: &Rr3Manifest, kind: &str) -> Result<(), Rr3Err> {
    rr3_rk_db(tool, m, kind, None)?;
    rr3_rk_run(tool, &["ef".into()])?;
    rr3_rk_run(tool, &["rd".into()])
}

fn rr3_rk_do_full(tool: &str, m: &Rr3Manifest, kind: &str) -> Result<PathBuf, Rr3Err> {
    let (img, loader) = rr3_rk_art(m)?;
    rr3_rk_db(tool, m, kind, loader)?;
    rr3_rk_run(
        tool,
        &["wl".into(), "0".into(), img.to_string_lossy().to_string()],
    )?;
    rr3_rk_run(tool, &["rd".into()])?;
    Ok(img)
}

pub fn rr3_rk_flash_with(
    tool: &str,
    view: &RkUsbView,
    p: &Rr3Plan,
    a: &Rr3Args,
) -> Result<String, Rr3Err> {
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "RK maskrom 写入需显式 --yes 确认",
            "先 plan 预检；确认设备后加 --yes",
        ));
    }
    let dev = rr3_rk_pick(view)?;
    if p.mode == "erase" {
        rr3_rk_do_erase(tool, &p.manifest, dev.kind)?;
        return Ok(rr3_rk_erase_reply(a, &dev));
    }
    let img = rr3_rk_do_full(tool, &p.manifest, dev.kind)?;
    Ok(rr3_rk_reply(a, &dev, &p.mode, &img))
}

pub fn rr3_flash_dev(p: &Rr3Plan, a: &Rr3Args) -> Result<String, Rr3Err> {
    if p.target.family == "block" {
        return crate::blk::rr3_blk_flash_with(&crate::block::Rr3SysView::default(), p, a);
    }
    if rr3_is_rk(&p.target.family) {
        let tool = rr3_rk_tool()?;
        return rr3_rk_flash_with(&tool, &RkUsbView::default(), p, a);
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

#[cfg(test)]
mod tests;
