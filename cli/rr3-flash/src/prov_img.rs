// SPDX-License-Identifier: Apache-2.0
//! Pi 工厂镜像供给分区注入（N-16②）：消费 provision TOML → 白名单校验 → 写分区 →
//! 回读比对。ext4 分区用 debugfs（无需特权）；vfat 引导分区用 fatfs 库内写入。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET, RR3_USAGE};
use crate::prov;
use crate::targets::rr3_target_find;

pub(crate) use crate::fat_prov::RR3_PROV_VFAT;

const RR3_PROV_DEST: &str = "/boot/firmware/rr3-provision.toml";

fn rr3_img_err(msg: impl Into<String>) -> Rr3Err {
    rr3_err(RR3_FLASH, msg, "检查镜像路径/分区类型与 debugfs 工具")
}

fn rr3_img_ext4(f: &mut File) -> bool {
    let mut magic = [0u8; 2];
    f.seek(SeekFrom::Start(1080)).is_ok()
        & f.read_exact(&mut magic).is_ok()
        & (u16::from_le_bytes(magic) == 0xEF53)
}

fn rr3_img_dbg(img: &str, req: &str) -> Result<Output, Rr3Err> {
    Command::new("debugfs")
        .arg("-w")
        .arg("-R")
        .arg(req)
        .arg(img)
        .output()
        .map_err(|e| rr3_img_err(format!("debugfs 不可用: {e}")))
}

fn rr3_img_dbg_ok(img: &str, req: &str) -> Result<(), Rr3Err> {
    let out = rr3_img_dbg(img, req)?;
    out.status.success().then_some(()).ok_or_else(|| {
        rr3_img_err(format!(
            "debugfs 失败: {req}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    })
}

fn rr3_img_tmp(doc: &[u8]) -> Result<(File, PathBuf, String), Rr3Err> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("rr3-prov-{}-{nanos}.toml", std::process::id()));
    let mut opt = OpenOptions::new();
    opt.write(true).read(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    let mut f = opt
        .open(&path)
        .map_err(|e| rr3_img_err(format!("临时供给写入失败: {e}")))?;
    f.write_all(doc).and_then(|_| f.sync_all()).map_err(|e| {
        let _ = fs::remove_file(&path);
        rr3_img_err(format!("临时供给写入失败: {e}"))
    })?;
    let arg = crate::hold::rr3_fdarg(&mut f, &path)?;
    Ok((f, path, arg))
}

fn rr3_img_sync(f: &File) -> Result<(), Rr3Err> {
    f.sync_all()
        .map_err(|e| rr3_img_err(format!("镜像 fsync 失败: {e}")))
}

/// 镜像单 fd 形制门（S49-452）：O_NOFOLLOW + fstat 普通文件，一次打开贯穿
/// 判定/注入/回读，堵「先过门→按路径重开」被换包或插符号链接写穿。
fn rr3_img_file(img: &Path) -> Result<File, Rr3Err> {
    let mut opt = OpenOptions::new();
    opt.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW);
    }
    let f = opt.open(img).map_err(|e| {
        rr3_img_err(format!(
            "镜像 {} 打开失败（符号链接/只读/不存在均拒）: {e}",
            img.display()
        ))
    })?;
    let md = f
        .metadata()
        .map_err(|e| rr3_img_err(format!("镜像 {} 元数据失败: {e}", img.display())))?;
    if !md.file_type().is_file() {
        return Err(rr3_img_err(format!(
            "镜像 {} 不是普通文件，拒写",
            img.display()
        )));
    }
    Ok(f)
}

fn rr3_img_ext4_inject(f: &mut File, path: &Path, doc: &[u8]) -> Result<(), Rr3Err> {
    let img = crate::hold::rr3_fdarg(f, path)?;
    let (_tf, tmp_path, tmp) = rr3_img_tmp(doc)?;
    let _ = rr3_img_dbg(&img, "mkdir /boot");
    let _ = rr3_img_dbg(&img, "mkdir /boot/firmware");
    let _ = rr3_img_dbg(&img, &format!("rm {RR3_PROV_DEST}"));
    let rc = rr3_img_dbg_ok(&img, &format!("write {tmp} {RR3_PROV_DEST}"));
    let _ = fs::remove_file(&tmp_path);
    rc?;
    rr3_img_sync(f)?;
    let out = rr3_img_dbg(&img, &format!("cat {RR3_PROV_DEST}"))?;
    (out.status.success() & (out.stdout == doc))
        .then_some(())
        .ok_or_else(|| rr3_img_err("供给分区回读不一致"))
}

pub(crate) use crate::fat_prov::Rr3Slice;

fn rr3_img_cmp(back: Vec<u8>, doc: &[u8]) -> Result<(), Rr3Err> {
    crate::fat_prov::rr3_fat_cmp(back, doc)
}

fn rr3_img_slice(f: &File, base: u64, len: u64, what: &str) -> Result<Rr3Slice, Rr3Err> {
    let fd = f
        .try_clone()
        .map_err(|e| rr3_img_err(format!("{what}: {e}")))?;
    Rr3Slice::of(fd, base, len).map_err(|e| rr3_img_err(format!("{what}: {e}")))
}

fn rr3_img_vfat_len(f: &mut File) -> Result<u64, Rr3Err> {
    let len = f
        .metadata()
        .map_err(|e| rr3_img_err(format!("vfat 镜像元数据失败: {e}")))?
        .len();
    let need = crate::fat_prov::rr3_fat_bpb_need(f)
        .map_err(|e| rr3_img_err(format!("vfat 镜像 BPB 读取失败: {e}")))?;
    if need > len {
        return Err(rr3_img_err(format!(
            "vfat 镜像截断（BPB 声明 {need}B > 实际 {len}B）"
        )));
    }
    Ok(len)
}

fn rr3_img_vfat_verify(
    f: &File,
    base: u64,
    len: u64,
    doc: &[u8],
    what: &str,
) -> Result<(), Rr3Err> {
    rr3_img_sync(f)?;
    let slice = rr3_img_slice(f, base, len, what)?;
    crate::fat_prov::rr3_fat_read(slice).and_then(|back| rr3_img_cmp(back, doc))
}

fn rr3_img_vfat(f: &mut File, doc: &[u8]) -> Result<(), Rr3Err> {
    let len = rr3_img_vfat_len(f)?;
    let slice = rr3_img_slice(f, 0, len, "vfat 镜像打开失败")?;
    crate::fat_prov::rr3_fat_write(slice, doc)?;
    rr3_img_vfat_verify(f, 0, len, doc, "vfat 回读打开失败")
}

fn rr3_img_vfat_slice(f: &mut File, off: u64, size: u64, doc: &[u8]) -> Result<(), Rr3Err> {
    let slice = rr3_img_slice(f, off, size, "vfat 分区打开失败")?;
    crate::fat_prov::rr3_fat_write(slice, doc)?;
    rr3_img_vfat_verify(f, off, size, doc, "vfat 分区回读打开失败")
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
            crate::manifest::rr3_read_cap(Path::new(src), 4096).map_err(|e| {
                rr3_err(
                    RR3_USAGE,
                    format!("供给文件不可读: {e}"),
                    "先运行 rr3-flash provision 生成",
                )
            })
        })
        .and_then(|doc| prov::rr3_prov_check_text(&doc).map(|_| doc))
}

fn rr3_img_apply(a: &Rr3Args, img: &str, f: &mut File, doc: &str) -> Result<String, Rr3Err> {
    if rr3_img_ext4(f) {
        rr3_img_ext4_inject(f, Path::new(img), doc.as_bytes())?;
        return Ok(rr3_img_reply(a, "ext4", RR3_PROV_DEST, doc.len(), img));
    }
    if let Some((off, size)) = crate::fat_prov::rr3_fat_mbr(f) {
        rr3_img_vfat_slice(f, off, size, doc.as_bytes())?;
        return Ok(rr3_img_reply(a, "vfat-mbr", RR3_PROV_VFAT, doc.len(), img));
    }
    rr3_img_vfat(f, doc.as_bytes())?;
    Ok(rr3_img_reply(a, "vfat", RR3_PROV_VFAT, doc.len(), img))
}

fn rr3_img_target(a: &Rr3Args) -> Result<crate::targets::Rr3Target, Rr3Err> {
    let t = a.req("--target").and_then(rr3_target_find)?;
    if matches!(t.family.as_str(), "block" | "rockchip") {
        return Ok(t);
    }
    Err(rr3_err(
        RR3_TARGET,
        format!("目标 {} 不走镜像供给注入（仅 block/rockchip）", t.id),
        "检查 --target 或运行 `rr3-flash targets --json`",
    ))
}

pub fn rr3_cmd_prov_img(a: &Rr3Args) -> Result<String, Rr3Err> {
    let t = a.req("--target").and_then(rr3_target_find)?;
    if t.family == "host" {
        return crate::prov_bundle::rr3_bundle_inject(a);
    }
    rr3_img_target(a)
        .and_then(|_| a.req("--image"))
        .and_then(|img| rr3_img_file(Path::new(img)).map(|f| (img, f)))
        .and_then(|(img, f)| rr3_img_doc(a).map(|doc| (img, f, doc)))
        .and_then(|(img, mut f, doc)| rr3_img_apply(a, img, &mut f, &doc))
}

#[cfg(test)]
mod tests;
