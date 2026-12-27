// SPDX-License-Identifier: Apache-2.0
//! RK 制品同 inode 持有（S49-445）：打开即核普通文件 → 同 fd 现算摘要与清单
//! 比对 → 以 `/proc/self/fd/N` 交给 rkdeveloptool。校验与工具读取是同一 inode，
//! 堵「清单验过→工具按路径打开前被换包/换链」的 TOCTOU 窗。

use std::path::{Path, PathBuf};

use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY};
use crate::esp::rr3_art_path;
use crate::manifest::{rr3_open_art, Rr3Artifact, Rr3Manifest};

/// 校验通过并持有 fd 的制品：`arg` 是传给工具的同 inode 路径（unix 为
/// `/proc/self/fd/N`），`path` 是原路径（回执展示用）。
pub(super) struct Rr3RkHold {
    _file: std::fs::File,
    pub(super) arg: String,
    pub(super) path: PathBuf,
}

/// 按 kind 定位制品：返回清单条目（摘要/尺寸真值）与同目录路径。
pub(super) fn rr3_rk_find<'a>(
    m: &'a Rr3Manifest,
    kind: &str,
) -> Option<(&'a Rr3Artifact, PathBuf)> {
    m.artifacts
        .iter()
        .find(|a| a.kind == kind)
        .map(|a| (a, rr3_art_path(m, a)))
}

/// 打开制品（单 fd 形制门）→ 同 fd 现算摘要/字节数比对清单 → 交 fd 路径。
pub(super) fn rr3_rk_hold(m: &Rr3Manifest, kind: &str, what: &str) -> Result<Rr3RkHold, Rr3Err> {
    let Some((a, path)) = rr3_rk_find(m, kind) else {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("清单缺 {kind} 制品"),
            "补齐清单 artifacts 后重试",
        ));
    };
    let mut f = rr3_open_art(&path, RR3_INTEGRITY, what, "重新拉取制品")?;
    rr3_rk_digest(&mut f, a)?;
    let arg = rr3_rk_fdarg(&mut f, &path)?;
    Ok(Rr3RkHold {
        _file: f,
        arg,
        path,
    })
}

/// 同 fd 现算摘要与字节数：与清单声明逐项比对，换包/截断即点名拒。
fn rr3_rk_digest(f: &mut std::fs::File, a: &Rr3Artifact) -> Result<(), Rr3Err> {
    let (hash, size) = crate::verify::rr3_art_digest(f).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("制品 {} 不可读: {e}", a.name),
            "确认制品随清单同目录存在且可读",
        )
    })?;
    let got = rr_ota::sign::rr3_hex_encode(&hash);
    if size != a.size || got != a.sha256 {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!(
                "制品 {} 校验失败（声明 {}B/{}，实得 {size}B/{got}）",
                a.name, a.size, a.sha256
            ),
            "重新拉取/构建制品；禁止跳过完整性校验",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn rr3_rk_fdarg(f: &mut std::fs::File, path: &Path) -> Result<String, Rr3Err> {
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
fn rr3_rk_fdarg(_f: &mut std::fs::File, path: &Path) -> Result<String, Rr3Err> {
    Ok(path.to_string_lossy().to_string())
}
