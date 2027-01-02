// SPDX-License-Identifier: Apache-2.0
//! host-distro 包/配置快照备份与回滚（0.0.8 R3-a2）：tar.gz 快照
//! `etc/rockrobot3`（必需）与包清单（存在则收），旁写 `.meta` CRC；恢复前核
//! CRC 并以同 inode fd 交 tar 解包，坏快照零改动。

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_TARGET, RR3_USAGE};
use crate::tar_util::rr3_tar_run;

fn rr3_hs_root(a: &Rr3Args) -> Result<PathBuf, Rr3Err> {
    let root = PathBuf::from(a.val("--root").unwrap_or("/"));
    if !root.is_dir() {
        return Err(rr3_err(
            RR3_TARGET,
            format!("快照根目录不存在: {}", root.display()),
            "检查 --root（host-distro 装机树根）",
        ));
    }
    Ok(root)
}

fn rr3_hs_digest(p: &Path) -> Result<(String, u32, u64), Rr3Err> {
    crate::manifest::rr3_open_art(p, RR3_INTEGRITY, "快照", "重新备份").and_then(|mut f| {
        crate::verify::rr3_art_digest(&mut f)
            .map_err(|e| rr3_err(RR3_INTEGRITY, format!("快照摘要失败: {e}"), "检查快照文件"))
            .and_then(|(hash, size)| {
                crate::bkmeta::rr3_bk_crc_file(&mut f)
                    .map(|crc| (crate::backup::rr3_bk_hex(&hash), crc, size))
            })
    })
}

fn rr3_hs_reply_bk(a: &Rr3Args, root: &Path, out: &str, size: u64, sha: &str, crc: u32) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "backup", "adapter": "host-snapshot",
            "root": root, "path": out, "size": size,
            "sha256": sha, "crc32": format!("{crc:08x}"),
        })
        .to_string()
    } else {
        format!(
            "备份 PASS: adapter=host-snapshot root={} path={out} size={size} sha256={sha} crc32={crc:08x}",
            root.display()
        )
    }
}

fn rr3_hs_src_ok(root: &Path) -> Result<(), Rr3Err> {
    if root.join("etc/rockrobot3").is_dir() {
        return Ok(());
    }
    Err(rr3_err(
        RR3_TARGET,
        format!("快照源缺失: {}/etc/rockrobot3", root.display()),
        "确认 --root 为已安装的 host-distro 根",
    ))
}

fn rr3_hs_bk_args(a: &Rr3Args) -> Result<(String, PathBuf), Rr3Err> {
    a.req("--out").and_then(|out| {
        crate::backup::rr3_bk_out_check(out)
            .and_then(|_| rr3_hs_root(a))
            .and_then(|root| rr3_hs_src_ok(&root).map(|_| (out.to_string(), root)))
    })
}

fn rr3_hs_pack(root: &Path, tmp: &Path) -> Result<(), Rr3Err> {
    let mut args: Vec<std::ffi::OsString> = vec![
        "-czf".into(),
        tmp.into(),
        "-C".into(),
        root.into(),
        "etc/rockrobot3".into(),
    ];
    if root.join("var/lib/dpkg/status").is_file() {
        args.push("var/lib/dpkg/status".into());
    }
    rr3_tar_run(&args, "打包快照", "检查快照路径/权限/磁盘空间").map(|_| ())
}

fn rr3_hs_digest_ok(
    res: Result<(String, u32, u64), Rr3Err>,
    tmp: &Path,
) -> Result<(String, u32, u64), Rr3Err> {
    match res {
        Ok(v) => Ok(v),
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            Err(e)
        }
    }
}

fn rr3_hs_commit(out: &str, tmp: &Path) -> Result<(String, u32, u64), Rr3Err> {
    rr3_hs_digest_ok(rr3_hs_digest(tmp), tmp).and_then(|(sha, crc, size)| {
        std::fs::rename(tmp, out)
            .map_err(|e| {
                let _ = std::fs::remove_file(tmp);
                rr3_err(RR3_FLASH, format!("快照落位失败: {e}"), "检查 --out 路径")
            })
            .and_then(|_| {
                crate::bkmeta::rr3_bk_meta_write(Path::new(out), size, crc, &sha)
                    .map(|_| (sha, crc, size))
            })
    })
}

pub fn rr3_host_backup(a: &Rr3Args) -> Result<String, Rr3Err> {
    rr3_hs_bk_args(a).and_then(|(out, root)| {
        let tmp = PathBuf::from(format!("{out}.{}.tmp", std::process::id()));
        // 独占预建临时件：防预置符号链接把 tar 输出写穿到任意文件。
        crate::backup::rr3_bk_tmp_new(&tmp, "快照")
            .and_then(|_| {
                rr3_hs_pack(&root, &tmp).inspect_err(|_| {
                    let _ = std::fs::remove_file(&tmp);
                })
            })
            .and_then(|_| rr3_hs_commit(&out, &tmp))
            .map(|(sha, crc, size)| rr3_hs_reply_bk(a, &root, &out, size, &sha, crc))
    })
}

fn rr3_hs_src(a: &Rr3Args) -> Result<(crate::hold::Rr3Hold, String), Rr3Err> {
    a.req("--from").and_then(|src| {
        let path = Path::new(src);
        crate::manifest::rr3_open_art(path, RR3_INTEGRITY, "快照文件", "检查快照").and_then(
            |mut f| {
                crate::verify::rr3_art_digest(&mut f)
                    .map_err(|e| {
                        rr3_err(RR3_INTEGRITY, format!("快照摘要失败: {e}"), "检查快照文件")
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

fn rr3_hs_reply_rec(a: &Rr3Args, root: &Path, src: &str, sha: &str) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "recover", "adapter": "host-snapshot",
            "root": root, "path": src, "sha256": sha,
        })
        .to_string()
    } else {
        format!(
            "恢复 PASS: adapter=host-snapshot root={} path={src} sha256={sha}",
            root.display()
        )
    }
}

fn rr3_hs_rec_yes(a: &Rr3Args) -> Result<(), Rr3Err> {
    if a.has("--yes") {
        return Ok(());
    }
    Err(rr3_err(
        RR3_USAGE,
        "快照回滚需显式 --yes 确认（会覆盖目标配置树）",
        "确认目标与快照后加 --yes",
    ))
}

pub fn rr3_host_recover(a: &Rr3Args) -> Result<String, Rr3Err> {
    rr3_hs_rec_yes(a).and_then(|_| {
        rr3_hs_root(a).and_then(|root| {
            rr3_hs_src(a).and_then(|(hold, sha)| {
                let args: Vec<std::ffi::OsString> = vec![
                    "-xzf".into(),
                    hold.arg.clone().into(),
                    "-C".into(),
                    root.clone().into_os_string(),
                ];
                rr3_tar_run(&args, "解包快照", "检查快照路径/权限/磁盘空间")
                    .map(|_| rr3_hs_reply_rec(a, &root, &hold.path.display().to_string(), &sha))
            })
        })
    })
}

#[cfg(test)]
mod tests;
