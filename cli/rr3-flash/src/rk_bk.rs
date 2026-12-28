// SPDX-License-Identifier: Apache-2.0
//! RK maskrom 备份/恢复（0.0.8 R3-a2）：`rl` 分段读回 + 摘要/CRC 元数据，
//! `wl` 回写备份（校验元数据后同 inode fd 交工具）；maskrom 回写需 `--loader`。

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_TARGET, RR3_USAGE};
use crate::rk::{rr3_rk_pick, rr3_rk_run, rr3_rk_tag, RkUsbView, Rr3RkDev};

fn rr3_rkbk_tmp(out: &str) -> Result<PathBuf, Rr3Err> {
    let p = PathBuf::from(format!("{out}.{}.tmp", std::process::id()));
    let mut opt = std::fs::OpenOptions::new();
    opt.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    opt.open(&p)
        .map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("RK 备份临时文件创建失败: {e}（{}）", p.display()),
                "检查 --out 目录/残留文件",
            )
        })
        .map(|_| p)
}

fn rr3_rkbk_size(a: &Rr3Args) -> Result<u64, Rr3Err> {
    a.req("--size")
        .and_then(crate::backup::rr3_bk_size)
        .and_then(|n| {
            if n % 512 != 0 {
                return Err(rr3_err(
                    RR3_USAGE,
                    format!("RK 备份长度须按 512B 扇区对齐: {n}"),
                    "传 512 的整数倍（如 0x1000）",
                ));
            }
            Ok(n)
        })
}

fn rr3_rkbk_digest(p: &Path, size: u64) -> Result<(String, u32), Rr3Err> {
    crate::manifest::rr3_open_art(p, RR3_INTEGRITY, "RK 备份", "重新备份").and_then(|mut f| {
        crate::verify::rr3_art_digest(&mut f)
            .map_err(|e| {
                rr3_err(
                    RR3_INTEGRITY,
                    format!("RK 备份摘要失败: {e}"),
                    "检查临时文件可读性",
                )
            })
            .and_then(|(hash, n)| {
                if n != size {
                    return Err(rr3_err(
                        RR3_INTEGRITY,
                        format!("RK 备份长度不符: 请求 {size}B，实得 {n}B"),
                        "检查 maskrom 状态/容量后重试",
                    ));
                }
                crate::bkmeta::rr3_bk_crc_file(&mut f)
                    .map(|crc| (crate::backup::rr3_bk_hex(&hash), crc))
            })
    })
}

fn rr3_rkbk_reply(
    a: &Rr3Args,
    dev: &Rr3RkDev,
    out: &str,
    size: u64,
    sha: &str,
    crc: u32,
) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "backup", "adapter": "rkdeveloptool",
            "device": rr3_rk_tag(dev), "path": out, "size": size,
            "sha256": sha, "crc32": format!("{crc:08x}"),
        })
        .to_string()
    } else {
        format!(
            "备份 PASS: adapter=rkdeveloptool device={} path={out} size={size} sha256={sha} crc32={crc:08x}",
            rr3_rk_tag(dev)
        )
    }
}

fn rr3_rkbk_args(a: &Rr3Args) -> Result<(String, u64), Rr3Err> {
    a.req("--out").and_then(|out| {
        crate::backup::rr3_bk_out_check(out)
            .and_then(|_| rr3_rkbk_size(a))
            .map(|size| (out.to_string(), size))
    })
}

fn rr3_rkbk_rl(
    tool: &str,
    view: &RkUsbView,
    out: &str,
    size: u64,
) -> Result<(Rr3RkDev, PathBuf), Rr3Err> {
    rr3_rk_pick(view).and_then(|dev| {
        rr3_rkbk_tmp(out).and_then(|tmp| {
            let args = vec![
                "rl".to_string(),
                "0".to_string(),
                (size / 512).to_string(),
                tmp.display().to_string(),
            ];
            rr3_rk_run(tool, &args)
                .inspect_err(|_| {
                    let _ = std::fs::remove_file(&tmp);
                })
                .map(|_| (dev, tmp))
        })
    })
}

fn rr3_rkbk_commit(out: &str, tmp: &Path, size: u64) -> Result<(String, u32), Rr3Err> {
    rr3_rkbk_digest(tmp, size)
        .inspect_err(|_| {
            let _ = std::fs::remove_file(tmp);
        })
        .and_then(|(sha, crc)| {
            std::fs::rename(tmp, out)
                .map_err(|e| {
                    let _ = std::fs::remove_file(tmp);
                    rr3_err(
                        RR3_FLASH,
                        format!("RK 备份落位失败: {e}"),
                        "检查 --out 路径",
                    )
                })
                .and_then(|_| {
                    crate::bkmeta::rr3_bk_meta_write(Path::new(out), size, crc, &sha)
                        .map(|_| (sha, crc))
                })
        })
}

pub fn rr3_rk_backup_with(tool: &str, view: &RkUsbView, a: &Rr3Args) -> Result<String, Rr3Err> {
    rr3_rkbk_args(a).and_then(|(out, size)| {
        rr3_rkbk_rl(tool, view, &out, size).and_then(|(dev, tmp)| {
            rr3_rkbk_commit(&out, &tmp, size)
                .map(|(sha, crc)| rr3_rkbk_reply(a, &dev, &out, size, &sha, crc))
        })
    })
}

fn rr3_rkbk_src(a: &Rr3Args) -> Result<(crate::hold::Rr3Hold, String), Rr3Err> {
    a.req("--from").and_then(|src| {
        let path = Path::new(src);
        crate::manifest::rr3_open_art(path, RR3_INTEGRITY, "备份文件", "检查备份").and_then(
            |mut f| {
                crate::verify::rr3_art_digest(&mut f)
                    .map_err(|e| {
                        rr3_err(
                            RR3_INTEGRITY,
                            format!("备份摘要失败: {e}"),
                            "检查备份文件可读性",
                        )
                    })
                    .and_then(|(hash, size)| {
                        let sha = crate::backup::rr3_bk_hex(&hash);
                        crate::bkmeta::rr3_bk_meta_check(path, &mut f, size, &sha)
                            .and_then(|_| crate::hold::rr3_hold_fd(f, path).map(|hold| (hold, sha)))
                    })
            },
        )
    })
}

fn rr3_rkbk_loader(a: &Rr3Args, kind: &str) -> Result<Option<crate::hold::Rr3Hold>, Rr3Err> {
    if kind != "maskrom" {
        return Ok(None);
    }
    let Some(path) = a.val("--loader") else {
        return Err(rr3_err(
            RR3_TARGET,
            "maskrom 恢复需显式 --loader <loader.bin>（先下载 loader 才能写盘）",
            "传 RK loader 制品路径后重试",
        ));
    };
    crate::manifest::rr3_open_art(Path::new(path), RR3_INTEGRITY, "RK loader", "检查 loader")
        .and_then(|f| crate::hold::rr3_hold_fd(f, Path::new(path)))
        .map(Some)
}

fn rr3_rkbk_reply_rec(a: &Rr3Args, dev: &Rr3RkDev, src: &str, sha: &str) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "recover", "adapter": "rkdeveloptool",
            "device": rr3_rk_tag(dev), "path": src, "sha256": sha,
        })
        .to_string()
    } else {
        format!(
            "恢复 PASS: adapter=rkdeveloptool device={} path={src} sha256={sha}",
            rr3_rk_tag(dev)
        )
    }
}

fn rr3_rkbk_rec_yes(a: &Rr3Args) -> Result<(), Rr3Err> {
    if a.has("--yes") {
        return Ok(());
    }
    Err(rr3_err(
        RR3_USAGE,
        "RK 恢复写设备需显式 --yes 确认",
        "先确认目标与备份文件",
    ))
}

fn rr3_rkbk_write(
    tool: &str,
    dev: &Rr3RkDev,
    a: &Rr3Args,
    hold: &crate::hold::Rr3Hold,
) -> Result<(), Rr3Err> {
    rr3_rkbk_loader(a, dev.kind)
        .and_then(|loader| {
            if let Some(ld) = loader {
                rr3_rk_run(tool, &["db".into(), ld.arg]).map(|_| ())
            } else {
                Ok(())
            }
        })
        .and_then(|_| rr3_rk_run(tool, &["wl".into(), "0".into(), hold.arg.clone()]).map(|_| ()))
}

pub fn rr3_rk_recover_with(tool: &str, view: &RkUsbView, a: &Rr3Args) -> Result<String, Rr3Err> {
    rr3_rkbk_rec_yes(a).and_then(|_| {
        rr3_rkbk_src(a).and_then(|(hold, sha)| {
            rr3_rk_pick(view).and_then(|dev| {
                rr3_rkbk_write(tool, &dev, a, &hold)
                    .map(|_| rr3_rkbk_reply_rec(a, &dev, &hold.path.display().to_string(), &sha))
            })
        })
    })
}

#[cfg(test)]
mod tests;
