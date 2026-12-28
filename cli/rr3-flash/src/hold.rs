// SPDX-License-Identifier: Apache-2.0
//! 制品同 inode 持有（S49-445/448）：打开即核普通文件 → 同 fd 现算摘要与清单
//! 比对 → 以 `/proc/self/fd/N` 交给外部烧录工具。校验与工具读取同一 inode，堵
//! 「清单验过→工具按路径打开前被换包/换链」的 TOCTOU 窗。

use std::path::{Path, PathBuf};

use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY};
use crate::manifest::{rr3_open_art, Rr3Artifact};

/// 校验通过并持有 fd 的制品：`arg` 是传给工具的同 inode 路径（unix 为
/// `/proc/self/fd/N`），`path` 是原路径（回执展示用）。
pub(crate) struct Rr3Hold {
    _file: std::fs::File,
    pub(crate) arg: String,
    pub(crate) path: PathBuf,
}

/// 打开制品（单 fd 形制门）→ 同 fd 现算摘要/字节数比对清单 → 交 fd 路径。
pub(crate) fn rr3_hold_open(path: &Path, a: &Rr3Artifact, what: &str) -> Result<Rr3Hold, Rr3Err> {
    let mut f = rr3_open_art(path, RR3_INTEGRITY, what, "重新拉取制品")?;
    crate::verify::rr3_art_match(&mut f, a, what)?;
    let arg = rr3_fdarg(&mut f, path)?;
    Ok(Rr3Hold {
        _file: f,
        arg,
        path: path.to_path_buf(),
    })
}

/// 已打开并核过形制/摘要的源 fd 直接持有交工具（S49-450：恢复面备份文件）。
pub(crate) fn rr3_hold_fd(f: std::fs::File, path: &Path) -> Result<Rr3Hold, Rr3Err> {
    let mut f = f;
    let arg = rr3_fdarg(&mut f, path)?;
    Ok(Rr3Hold {
        _file: f,
        arg,
        path: path.to_path_buf(),
    })
}

#[cfg(unix)]
pub(crate) fn rr3_fdarg(f: &mut std::fs::File, path: &Path) -> Result<String, Rr3Err> {
    use std::io::{Seek, SeekFrom};
    use std::os::fd::AsRawFd;
    f.seek(SeekFrom::Start(0)).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("制品 {} 定位失败: {e}", path.display()),
            "重新拉取制品",
        )
    })?;
    let fd = f.as_raw_fd();
    // SAFETY: fd 来自存活的 File，F_SETFD 只清 FD_CLOEXEC 标志。
    if unsafe { libc::fcntl(fd, libc::F_SETFD, 0) } < 0 {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("制品 {} 设置 fd 继承失败", path.display()),
            "检查系统 fcntl 状态",
        ));
    }
    Ok(format!("/proc/self/fd/{fd}"))
}

#[cfg(not(unix))]
pub(crate) fn rr3_fdarg(_f: &mut std::fs::File, path: &Path) -> Result<String, Rr3Err> {
    Ok(path.to_string_lossy().to_string())
}
