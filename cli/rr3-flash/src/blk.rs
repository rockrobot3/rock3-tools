// SPDX-License-Identifier: Apache-2.0
//! 通用块设备烧录适配（S45-2）：复用 block 安全库，把清单制品写到 SD/eMMC。
//! 默认拒绝系统盘与非可移动盘；显式 `--yes` 确认；写前容量/对齐校验；写后读回校验。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::block::{rr3_block_check, rr3_block_probe, rr3_block_write, Rr3BlockInfo, Rr3SysView};
use crate::cmds::Rr3Plan;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_MANIFEST, RR3_USAGE};
use crate::esp::rr3_art_path;
use crate::manifest::Rr3Manifest;

fn rr3_blk_pick(m: &Rr3Manifest) -> Result<(PathBuf, u64), Rr3Err> {
    let a = m
        .artifacts
        .iter()
        .find(|a| a.kind == "merged")
        .or_else(|| m.artifacts.first())
        .ok_or_else(|| rr3_err(RR3_MANIFEST, "清单无烧录制品", "检查 artifacts"))?;
    let p = rr3_art_path(m, a);
    if !p.is_file() {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("制品缺失: {}", p.display()),
            "重新拉取完整制品并核对清单",
        ));
    }
    let n = std::fs::metadata(&p)
        .map_err(|e| rr3_err(RR3_FLASH, format!("镜像不可读: {e}"), "检查制品路径"))?
        .len();
    Ok((p, n))
}

fn rr3_blk_json(info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> Value {
    json!({
        "ok": true,
        "command": "flash",
        "adapter": "block",
        "device": info.path,
        "name": info.name,
        "removable": info.removable,
        "system_disk": info.system,
        "image": img,
        "bytes": n,
        "sha256": sha,
        "verify_readback": true,
    })
}

fn rr3_blk_text(info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> String {
    format!(
        "烧录 PASS: adapter=block device={} image={} bytes={n} sha256={sha} verify_readback=true",
        info.path.display(),
        img.display()
    )
}

fn rr3_blk_allow(a: &Rr3Args) -> bool {
    a.has("--allow-fixed")
}

fn rr3_blk_json_mode(a: &Rr3Args) -> bool {
    a.has("--json")
}

fn rr3_blk_reply(a: &Rr3Args, info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> String {
    if rr3_blk_json_mode(a) {
        rr3_blk_json(info, img, n, sha).to_string()
    } else {
        rr3_blk_text(info, img, n, sha)
    }
}

pub fn rr3_blk_flash_with(
    view: &Rr3SysView<'_>,
    p: &Rr3Plan,
    a: &Rr3Args,
) -> Result<String, Rr3Err> {
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "写块设备需显式 --yes 确认（危险操作未确认即拒绝）",
            "先跑 --check-only 预检；确认设备后加 --yes",
        ));
    }
    let dev = Path::new(a.req("--device")?);
    let info = rr3_block_probe(dev, view)?;
    let (img, len) = rr3_blk_pick(&p.manifest)?;
    let allow = rr3_blk_allow(a);
    rr3_block_check(&info, len, allow)?;
    let (sha, n) = rr3_block_write(&info, &img, 0, allow, true)?;
    Ok(rr3_blk_reply(a, &info, &img, n, &sha))
}

fn rr3_blk_bk_json(info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> Value {
    json!({
        "ok": true, "command": "recover", "adapter": "block",
        "device": info.path, "image": img, "bytes": n, "sha256": sha, "verify_readback": true,
    })
}

fn rr3_blk_bk_text(info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> String {
    format!(
        "恢复 PASS: adapter=block device={} image={} bytes={n} sha256={sha}",
        info.path.display(),
        img.display()
    )
}

fn rr3_blk_bk_reply(a: &Rr3Args, info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> String {
    if rr3_blk_json_mode(a) {
        rr3_blk_bk_json(info, img, n, sha).to_string()
    } else {
        rr3_blk_bk_text(info, img, n, sha)
    }
}

pub fn rr3_blk_recover_with(view: &Rr3SysView<'_>, a: &Rr3Args) -> Result<String, Rr3Err> {
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "恢复写设备需显式 --yes 确认",
            "确认目标与备份镜像",
        ));
    }
    let dev = Path::new(a.req("--device")?);
    let from = Path::new(a.req("--from")?);
    let info = rr3_block_probe(dev, view)?;
    let len = std::fs::metadata(from)
        .map_err(|e| rr3_err(RR3_FLASH, format!("备份镜像不可读: {e}"), "检查 --from"))?
        .len();
    let allow = rr3_blk_allow(a);
    rr3_block_check(&info, len, allow)?;
    let (sha, n) = rr3_block_write(&info, from, 0, allow, true)?;
    Ok(rr3_blk_bk_reply(a, &info, from, n, &sha))
}

#[cfg(test)]
mod tests;
