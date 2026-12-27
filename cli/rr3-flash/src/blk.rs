// SPDX-License-Identifier: Apache-2.0
//! 通用块设备烧录适配（S45-2）：复用 block 安全库，把清单制品写到 SD/eMMC。
//! 默认拒绝系统盘与非可移动盘；显式 `--yes` 确认；写前容量/对齐校验；写后读回校验。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::block::{
    rr3_block_check, rr3_block_erase, rr3_block_probe, rr3_block_write, Rr3BlockInfo, Rr3SysView,
};
use crate::cmds::Rr3Plan;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_MANIFEST, RR3_USAGE};
use crate::esp::rr3_art_path;
use crate::manifest::{rr3_art_len, Rr3Manifest};

fn rr3_blk_ext(p: &Path) -> Option<&'static str> {
    let ext = p.extension().and_then(|x| x.to_str())?;
    [("xz", "xz"), ("gz", "gzip")]
        .into_iter()
        .find(|(k, _)| *k == ext)
        .map(|(_, tool)| tool)
}

fn rr3_blk_stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn rr3_img_reg(img: &Path) -> Result<(), Rr3Err> {
    rr3_art_len(img, RR3_INTEGRITY, "镜像", "检查制品路径").map(|_| ())
}

/// 解压临时镜像独占新建（`create_new` + unix 0600）：不跟预置符号链接写穿，
/// 与 ota `.part`/rr-ipc tmp 同一纪律（root 侧烧录器不得成为任意文件截断器）。
fn rr3_blk_tmp(out: &Path) -> Result<std::fs::File, Rr3Err> {
    let mut opt = std::fs::OpenOptions::new();
    opt.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    opt.open(out).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("临时镜像创建失败: {e}（{}）", out.display()),
            "检查 /tmp 空间与同名残留/预置链接",
        )
    })
}

fn rr3_blk_stop(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn rr3_blk_spawn(tool: &str, img: &Path) -> Result<std::process::Child, Rr3Err> {
    use std::process::Stdio;
    Command::new(tool)
        .arg("-dc")
        .arg("--")
        .arg(img)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("无法启动 {tool}: {e}"),
                "安装 xz/gzip 或使用未压缩镜像",
            )
        })
}

fn rr3_blk_unpack(tool: &str, img: &Path, f: &mut std::fs::File, max: u64) -> Result<(), Rr3Err> {
    use std::io::Read;
    let mut child = rr3_blk_spawn(tool, img)?;
    let Some(mut out) = child.stdout.take() else {
        rr3_blk_stop(&mut child);
        return Err(rr3_err(
            RR3_FLASH,
            format!("{tool} 未提供解压输出管道"),
            "检查工具版本后重试",
        ));
    };
    let mut reader = (&mut out).take(max.saturating_add(1));
    let total = match std::io::copy(&mut reader, f) {
        Ok(n) => n,
        Err(e) => {
            rr3_blk_stop(&mut child);
            return Err(rr3_err(
                RR3_FLASH,
                format!("镜像解压写入失败: {e}"),
                "检查 /tmp 空间与压缩镜像完整性",
            ));
        }
    };
    if total > max {
        rr3_blk_stop(&mut child);
        return Err(rr3_err(
            RR3_FLASH,
            format!("解压镜像超过目标设备容量上限 {max}B"),
            "核对目标设备容量与镜像来源，拒绝写盘",
        ));
    }
    let st = child.wait().map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("等待 {tool} 退出失败: {e}"),
            "检查系统进程状态后重试",
        )
    })?;
    if !st.success() {
        return Err(rr3_err(
            RR3_FLASH,
            format!("镜像解压失败: {}", img.display()),
            "检查压缩镜像完整性",
        ));
    }
    Ok(())
}

fn rr3_blk_decomp(img: &Path, max: u64) -> Result<(PathBuf, bool), Rr3Err> {
    rr3_img_reg(img)?;
    let Some(tool) = rr3_blk_ext(img) else {
        return Ok((img.to_path_buf(), false));
    };
    let out = std::env::temp_dir().join(format!(
        "rr3-flash-{}-{}.img",
        std::process::id(),
        rr3_blk_stamp()
    ));
    let mut f = rr3_blk_tmp(&out)?;
    let res = rr3_blk_unpack(tool, img, &mut f, max);
    drop(f);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    Ok((out, true))
}

fn rr3_blk_cleanup(p: &Path, tmp: bool) {
    if tmp {
        let _ = std::fs::remove_file(p);
    }
}

fn rr3_blk_len(p: &Path) -> Result<u64, Rr3Err> {
    rr3_art_len(p, RR3_FLASH, "镜像", "检查制品路径")
}

fn rr3_blk_pick(m: &Rr3Manifest) -> Result<(PathBuf, u64), Rr3Err> {
    let Some(a) = m.artifacts.iter().find(|a| a.kind == "merged") else {
        let kinds: Vec<&str> = m.artifacts.iter().map(|a| a.kind.as_str()).collect();
        return Err(rr3_err(
            RR3_MANIFEST,
            format!(
                "清单无磁盘镜像制品（kind=merged；现有: {}）",
                kinds.join(",")
            ),
            "整盘烧录只接受 kind=merged 镜像；distro-bundle 请走安装路径，禁止把包写入块设备",
        ));
    };
    let p = rr3_art_path(m, a);
    let n = rr3_art_len(&p, RR3_INTEGRITY, "制品", "重新拉取完整制品并核对清单")?;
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

fn rr3_blk_line(
    verb: &str,
    tail: &str,
    info: &Rr3BlockInfo,
    img: &Path,
    n: u64,
    sha: &str,
) -> String {
    format!(
        "{verb} PASS: adapter=block device={} image={} bytes={n} sha256={sha}{tail}",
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
        rr3_blk_line("烧录", " verify_readback=true", info, img, n, sha)
    }
}

fn rr3_blk_go(
    info: &Rr3BlockInfo,
    img: &Path,
    len: u64,
    allow: bool,
) -> Result<(String, u64), Rr3Err> {
    rr3_block_check(info, len, allow)?;
    rr3_block_write(info, img, 0, allow, true)
}

fn rr3_blk_apply(info: &Rr3BlockInfo, src: &Path, allow: bool) -> Result<(String, u64), Rr3Err> {
    let (img, tmp) = rr3_blk_decomp(src, info.size)?;
    let res = rr3_blk_len(&img).and_then(|len| rr3_blk_go(info, &img, len, allow));
    rr3_blk_cleanup(&img, tmp);
    res
}

fn rr3_blk_erase_reply(a: &Rr3Args, info: &Rr3BlockInfo, n: u64) -> String {
    if rr3_blk_json_mode(a) {
        json!({
            "ok": true, "command": "flash", "adapter": "block", "mode": "erase",
            "device": info.path, "name": info.name, "bytes": n, "verify_readback": true,
        })
        .to_string()
    } else {
        format!(
            "擦除 PASS: adapter=block device={} mode=erase bytes={n} verify_readback=true",
            info.path.display()
        )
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
    let allow = rr3_blk_allow(a);
    if p.mode == "erase" {
        let n = rr3_block_erase(&info, allow)?;
        return Ok(rr3_blk_erase_reply(a, &info, n));
    }
    let (raw, _) = rr3_blk_pick(&p.manifest)?;
    rr3_blk_apply(&info, &raw, allow).map(|(sha, n)| rr3_blk_reply(a, &info, &raw, n, &sha))
}

fn rr3_blk_bk_json(info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> Value {
    json!({
        "ok": true, "command": "recover", "adapter": "block",
        "device": info.path, "image": img, "bytes": n, "sha256": sha, "verify_readback": true,
    })
}

fn rr3_blk_bk_reply(a: &Rr3Args, info: &Rr3BlockInfo, img: &Path, n: u64, sha: &str) -> String {
    if rr3_blk_json_mode(a) {
        rr3_blk_bk_json(info, img, n, sha).to_string()
    } else {
        rr3_blk_line("恢复", "", info, img, n, sha)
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
    let allow = rr3_blk_allow(a);
    let (sha, n) = rr3_blk_apply(&info, from, allow)?;
    Ok(rr3_blk_bk_reply(a, &info, from, n, &sha))
}

#[cfg(test)]
mod tests;
