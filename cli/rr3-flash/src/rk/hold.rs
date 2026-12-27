// SPDX-License-Identifier: Apache-2.0
//! RK 制品持有面（S49-445）：按 kind 定位清单条目后委托 `crate::hold` 同 inode
//! 持有（摘要/尺寸与清单比对 + `/proc/self/fd/N` 交工具）。

use std::path::PathBuf;

use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY};
use crate::esp::rr3_art_path;
use crate::manifest::{Rr3Artifact, Rr3Manifest};

pub(super) use crate::hold::Rr3Hold as Rr3RkHold;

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

/// 打开制品并交同 inode fd 路径。
pub(super) fn rr3_rk_hold(m: &Rr3Manifest, kind: &str, what: &str) -> Result<Rr3RkHold, Rr3Err> {
    let Some((a, path)) = rr3_rk_find(m, kind) else {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("清单缺 {kind} 制品"),
            "补齐清单 artifacts 后重试",
        ));
    };
    crate::hold::rr3_hold_open(&path, a, what)
}
