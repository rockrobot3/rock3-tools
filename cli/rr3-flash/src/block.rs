// SPDX-License-Identifier: Apache-2.0
//! 通用块设备安全库（S42-4）：探测、系统盘保护、容量门、分块写入与读回校验。
//!
//! 规则真值 `image-manifest.toml [block]`：默认拒绝系统盘与非可移动盘；写前先做
//! 容量/镜像校验，失败零写入；写后可按需逐块读回比对。设备面与 sysfs/mounts 面
//! 可注入，便于合成镜像/假设备夹具单测。

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_PERMISSION, RR3_TARGET};
use crate::manifest::{rr3_art_len, rr3_open_art, rr3_read_cap};

mod dev;
mod erase;
pub use erase::rr3_block_erase;

pub const RR3_CHUNK_BYTES: usize = 1_048_576;

pub struct Rr3SysView<'a> {
    pub sys_root: &'a Path,
    pub mounts: &'a Path,
}

impl Default for Rr3SysView<'_> {
    fn default() -> Self {
        Self {
            sys_root: Path::new("/sys/class/block"),
            mounts: Path::new("/proc/self/mounts"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Rr3BlockInfo {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub logical: u64,
    pub removable: bool,
    pub system: bool,
}

fn rr3_read_u64(path: &Path, ctx: &str) -> Result<u64, Rr3Err> {
    let text = rr3_read_cap(path, 128).map_err(|e| {
        rr3_err(
            RR3_TARGET,
            format!("{ctx} 读取失败: {e}"),
            "确认设备存在且 sysfs 可读（块设备需 udev/sysfs）",
        )
    })?;
    text.trim().parse::<u64>().map_err(|e| {
        rr3_err(
            RR3_TARGET,
            format!("{ctx} 非整数: {e}"),
            "sysfs 字段异常，拒绝继续",
        )
    })
}

fn rr3_is_whole(name: &str) -> bool {
    name.starts_with("nvme") || name.starts_with("mmcblk") || name.starts_with("loop")
}

fn rr3_strip_whole(name: &str) -> String {
    let Some((head, tail)) = name.rsplit_once('p') else {
        return name.to_string();
    };
    let tail_ok = !tail.is_empty() & tail.chars().all(|c| c.is_ascii_digit());
    let head_ok = head.chars().last().is_some_and(|c| c.is_ascii_digit());
    if tail_ok & head_ok {
        return head.to_string();
    }
    name.to_string()
}

pub fn rr3_base_name(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    if rr3_is_whole(&name) {
        return rr3_strip_whole(&name);
    }
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed.is_empty() {
        name
    } else {
        trimmed.to_string()
    }
}

fn rr3_mount_hit(src: &str, mnt: &str, base: &str) -> bool {
    if !src.starts_with("/dev/") || !matches!(mnt, "/" | "/boot" | "/boot/firmware") {
        return false;
    }
    rr3_base_name(Path::new(src)) == base
}

fn rr3_is_system(dev: &Path, mounts: &Path) -> bool {
    let Ok(text) = rr3_read_cap(mounts, 1_048_576) else {
        return true;
    };
    let base = rr3_base_name(dev);
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let src = it.next().unwrap_or("");
        let mnt = it.next().unwrap_or("");
        if rr3_mount_hit(src, mnt, &base) {
            return true;
        }
    }
    false
}

pub(crate) fn rr3_dev_ok(dev: &Path) -> bool {
    let Ok(m) = std::fs::metadata(dev) else {
        return false;
    };
    let ft = m.file_type();
    #[cfg(unix)]
    if std::os::unix::fs::FileTypeExt::is_block_device(&ft) {
        return true;
    }
    ft.is_file()
}

pub fn rr3_block_probe(dev: &Path, view: &Rr3SysView<'_>) -> Result<Rr3BlockInfo, Rr3Err> {
    let dev = dev::rr3_dev_path(dev);
    let Some(name) = dev
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    else {
        return Err(rr3_err(
            RR3_TARGET,
            "设备路径非法",
            "传 --device /dev/sdX 或块设备路径",
        ));
    };
    if !rr3_dev_ok(&dev) {
        return Err(rr3_err(
            RR3_TARGET,
            format!("设备不存在或非块设备/普通文件: {}", dev.display()),
            "确认设备已连接并具备读权限",
        ));
    }
    let sys = view.sys_root.join(&name);
    let sectors = rr3_read_u64(&sys.join("size"), "sysfs size")?;
    let logical = rr3_read_u64(&sys.join("queue/logical_block_size"), "logical_block_size")
        .unwrap_or(512)
        .max(512);
    let removable = rr3_read_u64(&sys.join("removable"), "sysfs removable").unwrap_or(0) != 0;
    let size = sectors.saturating_mul(512);
    Ok(Rr3BlockInfo {
        name,
        size,
        logical,
        removable,
        system: rr3_is_system(&dev, view.mounts),
        path: dev,
    })
}

pub(crate) fn rr3_block_gate(info: &Rr3BlockInfo, allow_fixed: bool) -> Result<(), Rr3Err> {
    if info.system {
        return Err(rr3_err(
            RR3_PERMISSION,
            format!(
                "拒绝写入系统盘: {}（{} 挂载于 / 或 /boot）",
                info.name,
                info.path.display()
            ),
            "系统盘保护不可绕过；请选择可移动目标设备",
        ));
    }
    if !info.removable && !allow_fixed {
        return Err(rr3_err(
            RR3_PERMISSION,
            format!(
                "拒绝写入非可移动设备: {}（{}）",
                info.name,
                info.path.display()
            ),
            "确认目标设备后显式传 --allow-fixed；默认仅允许可移动盘",
        ));
    }
    Ok(())
}

fn rr3_capacity_gate(info: &Rr3BlockInfo, image_len: u64) -> Result<(), Rr3Err> {
    if image_len == 0 || image_len > info.size {
        return Err(rr3_err(
            RR3_TARGET,
            format!(
                "容量门失败: 镜像 {image_len}B / 设备 {}B（{}）",
                info.size,
                info.path.display()
            ),
            "检查镜像与设备容量；拒绝越界写入",
        ));
    }
    Ok(())
}

pub fn rr3_block_check(
    info: &Rr3BlockInfo,
    image_len: u64,
    allow_fixed: bool,
) -> Result<(), Rr3Err> {
    rr3_block_gate(info, allow_fixed)?;
    rr3_capacity_gate(info, image_len)
}

fn rr3_copy_in(src: &mut std::fs::File, dst: &mut std::fs::File, len: u64) -> Result<(), Rr3Err> {
    let mut left = len;
    let mut buf = vec![0u8; RR3_CHUNK_BYTES];
    while left > 0 {
        let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
        let n = src
            .read(&mut buf[..want])
            .map_err(|e| rr3_err(RR3_FLASH, format!("读镜像失败: {e}"), "检查镜像文件可读性"))?;
        if n == 0 {
            return Err(rr3_err(
                RR3_FLASH,
                "镜像提前 EOF，写入中止",
                "重新获取完整镜像",
            ));
        }
        dst.write_all(&buf[..n]).map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("写设备失败: {e}"),
                "检查设备写权限/连接状态；保留现场",
            )
        })?;
        left -= n as u64;
    }
    Ok(())
}

fn rr3_cmp_chunk(
    img: &mut std::fs::File,
    out: &mut std::fs::File,
    a: &mut [u8],
    b: &mut [u8],
) -> Result<bool, Rr3Err> {
    img.read_exact(a)
        .map_err(|e| rr3_err(RR3_FLASH, format!("读镜像失败: {e}"), "检查镜像"))?;
    out.read_exact(b).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("设备读回失败: {e}"),
            "设备断开或读权限不足",
        )
    })?;
    Ok(a == b)
}

fn rr3_open_back(
    dev: &Path,
    image: &Path,
    offset: u64,
) -> Result<(std::fs::File, std::fs::File), Rr3Err> {
    let img = rr3_open_art(image, RR3_FLASH, "读回校验镜像", "检查镜像")?;
    let mut out = std::fs::File::open(dev).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("读回校验打开设备失败: {e}"),
            "检查设备读权限",
        )
    })?;
    out.seek(SeekFrom::Start(offset))
        .map_err(|e| rr3_err(RR3_FLASH, format!("设备定位失败: {e}"), "检查设备"))?;
    Ok((img, out))
}

fn rr3_verify_back(dev: &Path, image: &Path, offset: u64, len: u64) -> Result<(), Rr3Err> {
    let (mut img, mut out) = rr3_open_back(dev, image, offset)?;
    let mut left = len;
    let mut a = vec![0u8; RR3_CHUNK_BYTES];
    let mut b = vec![0u8; RR3_CHUNK_BYTES];
    while left > 0 {
        let want = usize::try_from(left.min(a.len() as u64)).unwrap_or(a.len());
        if !rr3_cmp_chunk(&mut img, &mut out, &mut a[..want], &mut b[..want])? {
            return Err(rr3_err(
                RR3_FLASH,
                "读回校验不一致，写入未通过",
                "检查设备/连接后重试；保留现场",
            ));
        }
        left -= want as u64;
    }
    Ok(())
}

fn rr3_align_gate(info: &Rr3BlockInfo, offset: u64) -> Result<(), Rr3Err> {
    if offset % info.logical != 0 {
        return Err(rr3_err(
            RR3_TARGET,
            format!("偏移 {offset} 未按逻辑块 {}B 对齐", info.logical),
            "按设备逻辑块大小对齐偏移",
        ));
    }
    Ok(())
}

pub(crate) fn rr3_image_len(image: &Path) -> Result<u64, Rr3Err> {
    rr3_art_len(image, RR3_FLASH, "镜像", "检查镜像路径")
}

fn rr3_block_span(
    info: &Rr3BlockInfo,
    image: &Path,
    offset: u64,
    allow_fixed: bool,
) -> Result<u64, Rr3Err> {
    let len = rr3_image_len(image)?;
    rr3_block_check(info, len, allow_fixed)?;
    rr3_align_gate(info, offset)?;
    let Some(end) = offset.checked_add(len) else {
        return Err(rr3_err(
            RR3_TARGET,
            "偏移+长度溢出",
            "检查 offset 与镜像大小",
        ));
    };
    if end > info.size {
        return Err(rr3_err(
            RR3_TARGET,
            format!("越界: offset {offset} + {len} > 设备 {}B", info.size),
            "修正偏移或更换容量足够的设备",
        ));
    }
    Ok(len)
}

fn rr3_block_digest(image: &Path) -> Result<[u8; 32], Rr3Err> {
    let (hash, _) = rr_ota::sign::rr3_image_digest(image)
        .map_err(|e| rr3_err(RR3_FLASH, format!("镜像摘要失败: {e}"), "检查镜像"))?;
    Ok(hash)
}

fn rr3_block_open(
    info: &Rr3BlockInfo,
    image: &Path,
) -> Result<(std::fs::File, std::fs::File), Rr3Err> {
    let src = rr3_open_art(image, RR3_FLASH, "镜像", "检查镜像")?;
    let dst = std::fs::OpenOptions::new()
        .write(true)
        .open(&info.path)
        .map_err(|e| {
            rr3_err(
                RR3_PERMISSION,
                format!("打开设备写失败: {e}"),
                "检查设备写权限（通常需 root/udev 规则）",
            )
        })?;
    Ok((src, dst))
}

fn rr3_block_sync(dst: &mut std::fs::File) -> Result<(), Rr3Err> {
    dst.sync_all()
        .map_err(|e| rr3_err(RR3_FLASH, format!("设备刷盘失败: {e}"), "检查设备连接"))
}

fn rr3_block_stream(
    info: &Rr3BlockInfo,
    image: &Path,
    offset: u64,
    len: u64,
) -> Result<(), Rr3Err> {
    let (mut src, mut dst) = rr3_block_open(info, image)?;
    dst.seek(SeekFrom::Start(offset))
        .map_err(|e| rr3_err(RR3_FLASH, format!("设备定位失败: {e}"), "检查设备"))?;
    rr3_copy_in(&mut src, &mut dst, len)?;
    rr3_block_sync(&mut dst)
}

pub fn rr3_block_write(
    info: &Rr3BlockInfo,
    image: &Path,
    offset: u64,
    allow_fixed: bool,
    verify: bool,
) -> Result<(String, u64), Rr3Err> {
    let len = rr3_block_span(info, image, offset, allow_fixed)?;
    let hash = rr3_block_digest(image)?;
    rr3_block_stream(info, image, offset, len)?;
    if verify {
        rr3_verify_back(&info.path, image, offset, len)?;
    }
    Ok((rr_ota::sign::rr3_hex_encode(&hash), len))
}
