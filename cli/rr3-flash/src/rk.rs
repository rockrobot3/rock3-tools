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
use crate::manifest::{Rr3Artifact, Rr3Manifest};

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

pub fn rr3_rk_tool() -> String {
    std::env::var("RR3_RKDEV").unwrap_or_else(|_| "rkdeveloptool".to_string())
}

fn rr3_rk_vid_ok(vid: &str) -> bool {
    vid == ROCKCHIP_VID
}

fn rr3_rk_pid_ok(pid: &str) -> bool {
    ROCKCHIP_PIDS.contains(&pid)
}

fn rr3_rk_is_mask(pid: &str) -> bool {
    pid == "330c"
}

fn rr3_rk_tag(dev: &Rr3RkDev) -> String {
    format!("usb:{}:{}", dev.bus, dev.addr)
}

fn rr3_rk_read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
}

fn rr3_rk_one(dir: &Path) -> Option<Rr3RkDev> {
    let vid = rr3_rk_read(&dir.join("idVendor"))?;
    let pid = rr3_rk_read(&dir.join("idProduct"))?;
    if !rr3_rk_vid_ok(&vid) || !rr3_rk_pid_ok(&pid) {
        return None;
    }
    let bus = rr3_rk_read(&dir.join("busnum"))?;
    let addr = rr3_rk_read(&dir.join("devnum"))?;
    let kind = if rr3_rk_is_mask(&pid) {
        "maskrom"
    } else {
        "loader"
    };
    Some(Rr3RkDev {
        bus,
        addr,
        pid,
        kind,
    })
}

pub fn rr3_rk_scan(view: &RkUsbView) -> Vec<Rr3RkDev> {
    let rd = std::fs::read_dir(&view.root).ok();
    rd.into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| rr3_rk_one(&e.path()))
        .collect()
}

pub fn rr3_rk_pick(view: &RkUsbView) -> Result<Rr3RkDev, Rr3Err> {
    let mut devs = rr3_rk_scan(view);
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

fn rr3_rk_art(m: &Rr3Manifest) -> Result<(PathBuf, Option<PathBuf>), Rr3Err> {
    let loader = m.artifacts.iter().find(|a| a.kind == "loader");
    let Some(image) = m
        .artifacts
        .iter()
        .find(|a| a.kind == "merged")
        .or_else(|| m.artifacts.iter().find(|a| a.kind != "loader"))
    else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "清单无 RK 烧录镜像",
            "检查 artifacts",
        ));
    };
    let img = rr3_art_path(m, image);
    if !img.is_file() {
        return Err(rr3_err(RR3_MANIFEST, "RK 镜像缺失", "重新拉取制品"));
    }
    Ok((img, loader.map(|a: &Rr3Artifact| rr3_art_path(m, a))))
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
    let (img, loader) = rr3_rk_art(&p.manifest)?;
    let mut steps: Vec<Vec<String>> = Vec::new();
    if p.mode == "erase" {
        steps.push(vec!["ef".into()]);
    } else {
        let Some(ld) = loader else {
            return Err(rr3_err(
                RR3_MANIFEST,
                "RK 清单缺少 loader 制品",
                "full 模式需要 loader",
            ));
        };
        steps.push(vec!["db".into(), ld.to_string_lossy().to_string()]);
        steps.push(vec![
            "wl".into(),
            "0".into(),
            img.to_string_lossy().to_string(),
        ]);
    }
    steps.push(vec!["reset".into()]);
    for args in &steps {
        rr3_rk_run(tool, args)?;
    }
    Ok(rr3_rk_reply(a, &dev, &p.mode, &img))
}

pub fn rr3_flash_dev(p: &Rr3Plan, a: &Rr3Args) -> Result<String, Rr3Err> {
    if p.target.family == "block" {
        return crate::blk::rr3_blk_flash_with(&crate::block::Rr3SysView::default(), p, a);
    }
    if rr3_is_rk(&p.target.family) {
        let tool = rr3_rk_tool();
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
