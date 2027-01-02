// SPDX-License-Identifier: Apache-2.0
//! host-distro 部署包内嵌供给参数（0.0.8 R3-a2）：解包 → 写入
//! `rr3-provision.toml` → 重打包 → 回读校验 → 原子替换原包，坏供给零改动。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_TARGET, RR3_USAGE};
use crate::tar_util::rr3_tar_run;

const RR3_BUN_NAME: &str = "rr3-provision.toml";

fn rr3_bun_tmp(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("rr3-bundle-{tag}-{}-{nanos}", std::process::id()))
}

fn rr3_bun_run(args: &[OsString], what: &str) -> Result<Vec<u8>, Rr3Err> {
    rr3_tar_run(args, what, "检查部署包路径/格式与磁盘空间")
}

fn rr3_bun_file(image: &str) -> Result<PathBuf, Rr3Err> {
    let p = Path::new(image);
    std::fs::symlink_metadata(p)
        .map_err(|e| {
            rr3_err(
                RR3_TARGET,
                format!("部署包不存在: {image}（{e}）"),
                "检查 --image 路径",
            )
        })
        .and_then(|md| {
            if md.file_type().is_symlink() || !md.is_file() {
                return Err(rr3_err(
                    RR3_INTEGRITY,
                    format!("部署包不是普通文件或为符号链接: {image}"),
                    "传普通部署包文件路径",
                ));
            }
            Ok(p.to_path_buf())
        })
}

fn rr3_bun_doc(a: &Rr3Args) -> Result<String, Rr3Err> {
    a.req("--from").and_then(|from| {
        crate::manifest::rr3_read_cap(Path::new(from), 4096)
            .map_err(|e| {
                rr3_err(
                    RR3_USAGE,
                    format!("供给文件不可读: {e}"),
                    "先运行 rr3-flash provision 生成",
                )
            })
            .and_then(|doc| crate::prov::rr3_prov_check_text(&doc).map(|_| doc))
    })
}

fn rr3_bun_pack(src: &Path, tgz: &Path) -> Result<(), Rr3Err> {
    let args: Vec<OsString> = vec![
        "-czf".into(),
        tgz.into(),
        "-C".into(),
        src.into(),
        ".".into(),
    ];
    rr3_bun_run(&args, "重打包部署包").map(|_| ())
}

fn rr3_bun_verify(tgz: &Path, doc: &str) -> Result<(), Rr3Err> {
    let dir = rr3_bun_tmp("verify");
    let res = std::fs::create_dir_all(&dir)
        .map_err(|e| rr3_err(RR3_FLASH, format!("回读目录创建失败: {e}"), "检查 /tmp"))
        .and_then(|_| {
            let args: Vec<OsString> = vec![
                "-xzf".into(),
                tgz.into(),
                "-C".into(),
                dir.clone().into_os_string(),
            ];
            rr3_bun_run(&args, "回读部署包")
        })
        .and_then(|_| {
            std::fs::read_to_string(dir.join(RR3_BUN_NAME))
                .map_err(|e| rr3_err(RR3_FLASH, format!("部署包回读失败: {e}"), "重新打包"))
        })
        .and_then(|back| {
            if back == doc {
                Ok(())
            } else {
                Err(rr3_err(
                    RR3_FLASH,
                    "部署包供给回读不一致",
                    "重新执行 provision-image",
                ))
            }
        });
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn rr3_bun_reply(a: &Rr3Args, image: &str, doc: &str) -> String {
    if a.has("--json") {
        json!({
            "ok": true, "command": "provision-image", "target": "host-distro",
            "image": image, "embedded": RR3_BUN_NAME, "bytes": doc.len(),
            "partition_injected": true, "readback": true,
        })
        .to_string()
    } else {
        format!(
            "供给嵌入 PASS: target=host-distro image={image} embedded={RR3_BUN_NAME} bytes={} 回读一致",
            doc.len()
        )
    }
}

fn rr3_bun_prep(a: &Rr3Args) -> Result<(String, String, PathBuf), Rr3Err> {
    a.req("--image").and_then(|image| {
        rr3_bun_doc(a).and_then(|doc| rr3_bun_file(image).map(|img| (image.to_string(), doc, img)))
    })
}

fn rr3_bun_unpack(img: &Path, dir: &Path, doc: &str) -> Result<(), Rr3Err> {
    let ex: Vec<OsString> = vec!["-xzf".into(), img.into(), "-C".into(), dir.into()];
    rr3_bun_run(&ex, "解包部署包").and_then(|_| {
        std::fs::write(dir.join(RR3_BUN_NAME), doc.as_bytes())
            .map_err(|e| rr3_err(RR3_FLASH, format!("供给写入临时目录失败: {e}"), "检查 /tmp"))
    })
}

fn rr3_bun_swap(img: &Path, image: &str, dir: &Path, doc: &str) -> Result<(), Rr3Err> {
    rr3_bun_unpack(img, dir, doc).and_then(|_| {
        let tgz = PathBuf::from(format!("{image}.{}.tmp", std::process::id()));
        // 独占预建临时件：防预置符号链接把 tar 输出写穿到任意文件。
        let build = crate::backup::rr3_bk_tmp_new(&tgz, "部署包")
            .and_then(|_| rr3_bun_pack(dir, &tgz))
            .and_then(|_| rr3_bun_verify(&tgz, doc));
        if let Err(e) = build {
            let _ = std::fs::remove_file(&tgz);
            return Err(e);
        }
        std::fs::rename(&tgz, img).map_err(|e| {
            let _ = std::fs::remove_file(&tgz);
            rr3_err(
                RR3_FLASH,
                format!("部署包替换失败: {e}"),
                "检查 --image 路径",
            )
        })
    })
}

pub fn rr3_bundle_inject(a: &Rr3Args) -> Result<String, Rr3Err> {
    rr3_bun_prep(a).and_then(|(image, doc, img)| {
        let dir = rr3_bun_tmp("src");
        std::fs::create_dir_all(&dir)
            .map_err(|e| {
                rr3_err(
                    RR3_FLASH,
                    format!("部署包临时目录创建失败: {e}"),
                    "检查 /tmp",
                )
            })
            .and_then(|_| {
                let res = rr3_bun_swap(&img, &image, &dir, &doc);
                let _ = std::fs::remove_dir_all(&dir);
                res
            })
            .map(|_| rr3_bun_reply(a, &image, &doc))
    })
}

#[cfg(test)]
mod tests;
