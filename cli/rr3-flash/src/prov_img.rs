// SPDX-License-Identifier: Apache-2.0
//! Pi 工厂镜像供给分区注入（N-16②）：消费 provision TOML → 白名单校验 → 写分区 →
//! 回读比对。ext4 分区用 debugfs（无需特权）；vfat 引导分区用 mcopy（mtools）。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET, RR3_USAGE};
use crate::prov;
use crate::targets::{rr3_target_find, Rr3Target};

const RR3_PROV_DEST: &str = "/boot/firmware/rr3-provision.toml";
const RR3_PROV_VFAT: &str = "rr3-provision.toml";

fn rr3_img_err(msg: impl Into<String>) -> Rr3Err {
    rr3_err(RR3_FLASH, msg, "检查镜像路径/分区类型与 debugfs/mcopy 工具")
}

fn rr3_img_pi(t: Rr3Target) -> Result<Rr3Target, Rr3Err> {
    (t.id == "pi4b")
        .then_some(t)
        .ok_or_else(|| rr3_err(RR3_TARGET, "工厂镜像供给注入仅支持 pi4b", "检查 --target"))
}

fn rr3_img_ext4(img: &Path) -> bool {
    let Ok(mut f) = File::open(img) else {
        return false;
    };
    let mut magic = [0u8; 2];
    f.seek(SeekFrom::Start(1080)).is_ok()
        & f.read_exact(&mut magic).is_ok()
        & (u16::from_le_bytes(magic) == 0xEF53)
}

fn rr3_img_dbg(img: &Path, req: &str) -> Result<Output, Rr3Err> {
    Command::new("debugfs")
        .arg("-w")
        .arg("-R")
        .arg(req)
        .arg(img)
        .output()
        .map_err(|e| rr3_img_err(format!("debugfs 不可用: {e}")))
}

fn rr3_img_dbg_ok(img: &Path, req: &str) -> Result<(), Rr3Err> {
    let out = rr3_img_dbg(img, req)?;
    out.status.success().then_some(()).ok_or_else(|| {
        rr3_img_err(format!(
            "debugfs 失败: {req}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    })
}

fn rr3_img_tmp(doc: &[u8]) -> Result<PathBuf, Rr3Err> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("rr3-prov-{}-{nanos}.toml", std::process::id()));
    fs::write(&path, doc).map_err(|e| rr3_img_err(format!("临时供给写入失败: {e}")))?;
    Ok(path)
}

fn rr3_img_sync(img: &Path) -> Result<(), Rr3Err> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(img)
        .and_then(|f| f.sync_all())
        .map_err(|e| rr3_img_err(format!("镜像 fsync 失败: {e}")))
}

fn rr3_img_file(img: &Path) -> Result<&Path, Rr3Err> {
    img.is_file()
        .then_some(img)
        .ok_or_else(|| rr3_img_err(format!("镜像不存在: {}", img.display())))
}

fn rr3_img_ext4_inject(img: &Path, doc: &[u8]) -> Result<(), Rr3Err> {
    let tmp = rr3_img_tmp(doc)?;
    let _ = rr3_img_dbg(img, "mkdir /boot");
    let _ = rr3_img_dbg(img, "mkdir /boot/firmware");
    let _ = rr3_img_dbg(img, &format!("rm {RR3_PROV_DEST}"));
    let rc = rr3_img_dbg_ok(img, &format!("write {} {RR3_PROV_DEST}", tmp.display()));
    let _ = fs::remove_file(&tmp);
    rc?;
    rr3_img_sync(img)?;
    let out = rr3_img_dbg(img, &format!("cat {RR3_PROV_DEST}"))?;
    (out.status.success() & (out.stdout == doc))
        .then_some(())
        .ok_or_else(|| rr3_img_err("供给分区回读不一致"))
}

fn rr3_img_vfat(img: &Path, doc: &[u8]) -> Result<(), Rr3Err> {
    let tmp = rr3_img_tmp(doc)?;
    let copy = Command::new("mcopy")
        .arg("-o")
        .arg("-i")
        .arg(img)
        .arg(&tmp)
        .arg(format!("::{RR3_PROV_VFAT}"))
        .output();
    let _ = fs::remove_file(&tmp);
    let copy = copy.map_err(|e| rr3_img_err(format!("vfat 注入需 mcopy（mtools）: {e}")))?;
    if !copy.status.success() {
        return Err(rr3_img_err(format!(
            "mcopy 写入失败: {}",
            String::from_utf8_lossy(&copy.stderr).trim()
        )));
    }
    rr3_img_sync(img)?;
    let back = Command::new("mtype")
        .arg("-i")
        .arg(img)
        .arg(format!("::{RR3_PROV_VFAT}"))
        .output()
        .map_err(|e| rr3_img_err(format!("mtype 不可用: {e}")))?;
    (back.status.success() & (back.stdout == doc))
        .then_some(())
        .ok_or_else(|| rr3_img_err("供给分区回读不一致"))
}

fn rr3_img_reply(a: &Rr3Args, fs: &str, dest: &str, bytes: usize, image: &str) -> String {
    let text =
        format!("供给分区注入 PASS: image={image} fs={fs} path={dest} bytes={bytes} 回读一致");
    let js = json!({
        "ok": true, "command": "provision-image", "image": image, "fs": fs,
        "partition_path": dest, "bytes": bytes, "partition_injected": true, "readback": true,
    })
    .to_string();
    [text, js][usize::from(a.has("--json"))].clone()
}

fn rr3_img_doc(a: &Rr3Args) -> Result<String, Rr3Err> {
    a.req("--from")
        .and_then(|src| {
            fs::read_to_string(src).map_err(|e| {
                rr3_err(
                    RR3_USAGE,
                    format!("供给文件不可读: {e}"),
                    "先运行 rr3-flash provision 生成",
                )
            })
        })
        .and_then(|doc| prov::rr3_prov_check_text(&doc).map(|_| doc))
}

fn rr3_img_apply(a: &Rr3Args, img: &str, path: &Path, doc: &str) -> Result<String, Rr3Err> {
    if rr3_img_ext4(path) {
        rr3_img_ext4_inject(path, doc.as_bytes())?;
        Ok(rr3_img_reply(a, "ext4", RR3_PROV_DEST, doc.len(), img))
    } else {
        rr3_img_vfat(path, doc.as_bytes())?;
        Ok(rr3_img_reply(a, "vfat", RR3_PROV_VFAT, doc.len(), img))
    }
}

pub fn rr3_cmd_prov_img(a: &Rr3Args) -> Result<String, Rr3Err> {
    a.req("--target")
        .and_then(rr3_target_find)
        .and_then(rr3_img_pi)
        .and_then(|_| a.req("--image"))
        .and_then(|img| rr3_img_file(Path::new(img)).map(|p| (img, p)))
        .and_then(|(img, p)| rr3_img_doc(a).map(|doc| (img, p, doc)))
        .and_then(|(img, p, doc)| rr3_img_apply(a, img, p, &doc))
}

#[cfg(test)]
mod tests;
