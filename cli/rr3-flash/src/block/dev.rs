// SPDX-License-Identifier: Apache-2.0
//! 块设备路径解析与同对象写口（S49-466）：by-id/by-label 符号链接解析为真实设备
//! 路径后再做 sysfs 探测；写盘/擦除以 `O_NOFOLLOW` 打开并核对 fstat 身份等于探测
//! 时登记值，堵「门禁核过后路径被换包/换链」写到未核对象。

use std::path::{Path, PathBuf};

use super::Rr3BlockInfo;
use crate::err::{rr3_err, Rr3Err, RR3_PERMISSION};

pub(super) fn rr3_dev_path(dev: &Path) -> PathBuf {
    let link = std::fs::symlink_metadata(dev).is_ok_and(|m| m.file_type().is_symlink());
    if link {
        std::fs::canonicalize(dev).unwrap_or_else(|_| dev.to_path_buf())
    } else {
        dev.to_path_buf()
    }
}

#[cfg(unix)]
pub(super) fn rr3_dev_id(m: &std::fs::Metadata) -> (u64, u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino(), m.rdev())
}

#[cfg(not(unix))]
pub(super) fn rr3_dev_id(_m: &std::fs::Metadata) -> (u64, u64, u64) {
    (0, 0, 0)
}

pub(crate) fn rr3_dev_meta(dev: &Path) -> Option<std::fs::Metadata> {
    let m = std::fs::metadata(dev).ok()?;
    let ft = m.file_type();
    #[cfg(unix)]
    if std::os::unix::fs::FileTypeExt::is_block_device(&ft) {
        return Some(m);
    }
    ft.is_file().then_some(m)
}

/// 设备写口与探测同对象（S49-466）：打开并核对 fstat 身份等于探测时登记的
/// `dev_id`，拒绝「探测后路径被换包/换链」写到未核设备；写盘、读回、擦除共用
/// 返回的同一 fd，不再按路径重开。
pub(super) fn rr3_dev_open(info: &Rr3BlockInfo) -> Result<std::fs::File, Rr3Err> {
    rr3_dev_open_mode(info, true)
}

pub(crate) fn rr3_dev_open_ro(info: &Rr3BlockInfo) -> Result<std::fs::File, Rr3Err> {
    rr3_dev_open_mode(info, false)
}

fn rr3_dev_open_mode(info: &Rr3BlockInfo, write: bool) -> Result<std::fs::File, Rr3Err> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let f = opts.open(&info.path).map_err(|e| {
        rr3_err(
            RR3_PERMISSION,
            format!("打开设备失败: {e}"),
            "检查设备读写权限（通常需 root/udev 规则）",
        )
    })?;
    let m = f.metadata().map_err(|e| {
        rr3_err(
            RR3_PERMISSION,
            format!("读取设备元数据失败: {e}"),
            "检查设备连接",
        )
    })?;
    if rr3_dev_id(&m) != info.dev_id {
        return Err(rr3_err(
            RR3_PERMISSION,
            format!(
                "设备在探测后被替换: {}（拒绝操作未核对象）",
                info.path.display()
            ),
            "重新探测设备并确认目标后重试",
        ));
    }
    Ok(f)
}
