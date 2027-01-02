// SPDX-License-Identifier: Apache-2.0
//! ESP32 备份/恢复（S43-4）：esptool read_flash / write_flash 封装与摘要回执。
//! 备份要求显式 `--size`（字节或 0x hex），避免按错容量读片；恢复要求 `--yes`
//! 且源文件存在，写入失败按退出码 6 归因并保留现场。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::block::{rr3_block_probe, rr3_dev_open_ro, Rr3BlockInfo, Rr3SysView};
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_TARGET, RR3_USAGE};
use crate::esp::{rr3_esp_chip, rr3_esp_head, rr3_esp_port, rr3_esp_run};
use crate::manifest::rr3_open_art;
use crate::targets::Rr3Target;

#[derive(Debug)]
pub struct Rr3BkOut {
    pub action: String,
    pub target: String,
    pub port: String,
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
    pub tool: String,
}

pub(crate) fn rr3_bk_size(text: &str) -> Result<u64, Rr3Err> {
    let hex = text.strip_prefix("0x");
    let digits = hex.unwrap_or(text);
    let radix = if hex.is_some() { 16 } else { 10 };
    u64::from_str_radix(digits, radix)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| {
            rr3_err(
                RR3_USAGE,
                format!("--size 须为正整数（字节或 0x 十六进制）: {text}"),
                "传 flash 容量，如 0x400000",
            )
        })
}

pub(crate) fn rr3_bk_hex(bs: &[u8]) -> String {
    bs.iter().map(|b| format!("{b:02x}")).collect()
}

/// 备份文件单 fd 打开 + 现算摘要/字节数（S49-450）：形制门与摘要共用同一句柄，
/// 不再「先形制门再按路径重开算摘要」。
fn rr3_bk_open(
    path: &Path,
    what: &str,
    hint: &str,
) -> Result<(std::fs::File, String, u64), Rr3Err> {
    let mut f = rr3_open_art(path, RR3_INTEGRITY, what, hint)?;
    let (sha, n) = crate::verify::rr3_art_digest(&mut f).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("{what}摘要失败: {e}"),
            "确认文件可读且未中断",
        )
    })?;
    Ok((f, rr3_bk_hex(&sha), n))
}

pub(crate) fn rr3_bk_out_check(out: &str) -> Result<(), Rr3Err> {
    let bad =
        std::fs::symlink_metadata(out).is_ok_and(|md| md.file_type().is_symlink() | !md.is_file());
    if bad {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("备份输出路径不是普通文件或为符号链接: {out}"),
            "换普通文件路径作为 --out",
        ));
    }
    Ok(())
}

fn rr3_bk_read(
    tool: &str,
    chip: &str,
    port: &str,
    out: &str,
    size: u64,
) -> Result<(String, u64), Rr3Err> {
    rr3_bk_out_check(out)?;
    let args = rr3_bk_args_read(chip, port, size, out);
    rr3_esp_run(tool, &args)?;
    let (_f, sha, n) = rr3_bk_open(
        Path::new(out),
        "备份文件",
        "传普通文件路径（符号链接/FIFO/设备均拒）",
    )?;
    if n != size {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("备份长度不符: 请求 {size}B，实得 {n}B（{}）", out),
            "检查串口/供电与 flash 容量；残缺备份不得用于恢复",
        ));
    }
    Ok((sha, n))
}

fn rr3_bk_args_read(chip: &str, port: &str, size: u64, out: &str) -> Vec<String> {
    let mut args = rr3_esp_head(chip, port, "read_flash");
    args.push("0x0".to_string());
    args.push(format!("0x{size:x}"));
    args.push(out.to_string());
    args
}

fn rr3_bk_args_write(chip: &str, port: &str, src: &str) -> Vec<String> {
    let mut args = rr3_esp_head(chip, port, "write_flash");
    args.push("0x0".to_string());
    args.push(src.to_string());
    args
}

fn rr3_bk_out(
    action: &str,
    target: &str,
    port: String,
    path: PathBuf,
    size: u64,
    sha256: String,
    tool: &str,
) -> Rr3BkOut {
    Rr3BkOut {
        action: action.to_string(),
        target: target.to_string(),
        port,
        path,
        size,
        sha256,
        tool: tool.to_string(),
    }
}

pub fn rr3_esp_backup_with(
    tool: &str,
    target: &Rr3Target,
    a: &Rr3Args,
) -> Result<Rr3BkOut, Rr3Err> {
    let chip = rr3_esp_chip(&target.id)?;
    let port = rr3_esp_port(a)?;
    let out = a.req("--out")?;
    let size = rr3_bk_size(a.req("--size")?)?;
    let (sha, n) = rr3_bk_read(tool, chip, &port, out, size)?;
    Ok(rr3_bk_out(
        "read_flash",
        &target.id,
        port,
        PathBuf::from(out),
        n,
        sha,
        tool,
    ))
}

/// 恢复源打开 + 同 fd 摘要 + 持有（S49-450）：摘要、读回执与 esptool 读取同 inode。
fn rr3_bk_recover_src(a: &Rr3Args) -> Result<(String, crate::hold::Rr3Hold, String, u64), Rr3Err> {
    let src = a.req("--from")?;
    let (f, sha, n) = rr3_bk_open(
        Path::new(src),
        "备份文件",
        "传普通文件路径（符号链接/FIFO/设备均拒）",
    )?;
    let hold = crate::hold::rr3_hold_fd(f, Path::new(src))?;
    Ok((src.to_string(), hold, sha, n))
}

pub fn rr3_esp_recover_with(
    tool: &str,
    target: &Rr3Target,
    a: &Rr3Args,
) -> Result<Rr3BkOut, Rr3Err> {
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "恢复写设备需显式 --yes 确认",
            "先确认目标与备份文件",
        ));
    }
    let chip = rr3_esp_chip(&target.id)?;
    let port = rr3_esp_port(a)?;
    let (src, hold, sha, n) = rr3_bk_recover_src(a)?;
    let args = rr3_bk_args_write(chip, &port, &hold.arg);
    rr3_esp_run(tool, &args)?;
    Ok(rr3_bk_out(
        "write_flash",
        &target.id,
        port,
        PathBuf::from(src),
        n,
        sha,
        tool,
    ))
}

/// 动作 → (命令名, 中文标签)：`read_flash` 为备份，其余（`write_flash`）为恢复。
fn rr3_bk_name(action: &str) -> (&'static str, &'static str) {
    if action == "read_flash" {
        ("backup", "备份")
    } else {
        ("recover", "恢复")
    }
}

pub fn rr3_bk_json(out: &Rr3BkOut) -> Value {
    json!({
        "ok": true, "command": rr3_bk_name(&out.action).0,
        "target": out.target, "port": out.port, "path": out.path, "size": out.size,
        "sha256": out.sha256, "tool": out.tool,
    })
}

fn rr3_bk_line(out: &Rr3BkOut) -> String {
    format!(
        "{} PASS: target={} port={} path={} size={} sha256={} tool={}",
        rr3_bk_name(&out.action).1,
        out.target,
        out.port,
        out.path.display(),
        out.size,
        out.sha256,
        out.tool
    )
}

pub fn rr3_bk_reply(a: &Rr3Args, out: &Rr3BkOut) -> String {
    if a.has("--json") {
        rr3_bk_json(out).to_string()
    } else {
        rr3_bk_line(out)
    }
}

fn rr3_bk_copy(
    src: &mut std::fs::File,
    dst: &mut std::fs::File,
    size: u64,
) -> Result<(String, u32), Rr3Err> {
    let mut crc = 0xFFFF_FFFFu32;
    let ctx = crate::stream::rr3_bk_copy_ctx();
    let hash = crate::stream::rr3_copy_hash(src, dst, size, &ctx, Some(&mut crc))?;
    Ok((rr3_bk_hex(&hash), !crc))
}

/// 独占新建临时件（create_new + unix 0600）：不跟预置符号链接写穿。
pub(crate) fn rr3_bk_tmp_new(p: &Path, what: &str) -> Result<std::fs::File, Rr3Err> {
    let mut opt = std::fs::OpenOptions::new();
    opt.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    opt.open(p).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("{what}临时文件创建失败: {e}（{}）", p.display()),
            "检查 --out 目录/残留文件",
        )
    })
}

fn rr3_bk_file_open(out: &str) -> Result<(PathBuf, std::fs::File), Rr3Err> {
    rr3_bk_out_check(out)?;
    let tmp = PathBuf::from(format!("{out}.{}.tmp", std::process::id()));
    let f = rr3_bk_tmp_new(&tmp, "备份")?;
    Ok((tmp, f))
}

fn rr3_bk_commit(out: &str, tmp: &Path, f: std::fs::File) -> Result<(), Rr3Err> {
    f.sync_all()
        .map_err(|e| rr3_err(RR3_FLASH, format!("备份刷盘失败: {e}"), "检查磁盘空间"))?;
    drop(f);
    std::fs::rename(tmp, out).map_err(|e| {
        let _ = std::fs::remove_file(tmp);
        rr3_err(RR3_FLASH, format!("备份落位失败: {e}"), "检查 --out 路径")
    })
}

/// 备份应答载荷：块/RK 共用 adapter/设备/路径/长度/摘要/CRC 六元组。
pub(crate) struct Rr3BkReply<'a> {
    pub(crate) adapter: &'a str,
    pub(crate) dev: &'a str,
    pub(crate) target: Option<&'a str>,
    pub(crate) out: &'a str,
    pub(crate) size: u64,
    pub(crate) sha: &'a str,
    pub(crate) crc: u32,
}

impl<'a> Rr3BkReply<'a> {
    /// 构造公共字段；设备目标名（如有）用 [`Self::rr3_with_target`] 追加。
    pub(crate) fn rr3_new(
        adapter: &'a str,
        dev: &'a str,
        out: &'a str,
        size: u64,
        sha: &'a str,
        crc: u32,
    ) -> Self {
        Self {
            adapter,
            dev,
            target: None,
            out,
            size,
            sha,
            crc,
        }
    }

    /// 追加可选的清单目标名（块设备备份带 target，RK 无）。
    pub(crate) fn rr3_with_target(mut self, target: &'a str) -> Self {
        self.target = Some(target);
        self
    }
}

/// 备份应答公共件：JSON 或 PASS 行同源成形。
pub(crate) fn rr3_bk_reply_common(a: &Rr3Args, r: &Rr3BkReply<'_>) -> String {
    if a.has("--json") {
        let mut v = json!({
            "ok": true, "command": "backup", "adapter": r.adapter,
            "device": r.dev, "path": r.out, "size": r.size,
            "sha256": r.sha, "crc32": format!("{:08x}", r.crc),
        });
        if let Some(t) = r.target {
            v["target"] = json!(t);
        }
        v.to_string()
    } else {
        format!(
            "备份 PASS: adapter={} device={} path={} size={} sha256={} crc32={:08x}",
            r.adapter, r.dev, r.out, r.size, r.sha, r.crc
        )
    }
}

fn rr3_bk_reply_blk(
    a: &Rr3Args,
    info: &Rr3BlockInfo,
    out: &str,
    size: u64,
    sha: &str,
    crc: u32,
) -> String {
    let dev = info.path.display().to_string();
    let r = Rr3BkReply::rr3_new("block", &dev, out, size, sha, crc).rr3_with_target(&info.name);
    rr3_bk_reply_common(a, &r)
}

fn rr3_blk_bk_size(a: &Rr3Args, info: &Rr3BlockInfo) -> Result<u64, Rr3Err> {
    let size = match a.req("--size") {
        Ok(s) => rr3_bk_size(s)?,
        Err(_) => info.size,
    };
    if (size == 0) | (size > info.size) {
        return Err(rr3_err(
            RR3_TARGET,
            format!("备份长度 {size}B 超出设备容量 {}B", info.size),
            "检查 --size 与设备容量",
        ));
    }
    Ok(size)
}

fn rr3_bk_copy_ok(res: Result<(String, u32), Rr3Err>, tmp: &Path) -> Result<(String, u32), Rr3Err> {
    match res {
        Ok(v) => Ok(v),
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            Err(e)
        }
    }
}

fn rr3_blk_bk_store(info: &Rr3BlockInfo, out: &str, size: u64) -> Result<(String, u32), Rr3Err> {
    let mut src = rr3_dev_open_ro(info)?;
    let (tmp, mut dst) = rr3_bk_file_open(out)?;
    let (sha, crc) = rr3_bk_copy_ok(rr3_bk_copy(&mut src, &mut dst, size), &tmp)?;
    rr3_bk_commit(out, &tmp, dst)?;
    crate::bkmeta::rr3_bk_meta_write(Path::new(out), size, crc, &sha)?;
    Ok((sha, crc))
}

pub fn rr3_blk_backup_with(view: &Rr3SysView<'_>, a: &Rr3Args) -> Result<String, Rr3Err> {
    let dev = Path::new(a.req("--device")?);
    let out = a.req("--out")?;
    let info = rr3_block_probe(dev, view)?;
    let size = rr3_blk_bk_size(a, &info)?;
    let (sha, crc) = rr3_blk_bk_store(&info, out, size)?;
    Ok(rr3_bk_reply_blk(a, &info, out, size, &sha, crc))
}

#[cfg(test)]
mod tests;
