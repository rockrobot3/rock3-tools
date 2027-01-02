// SPDX-License-Identifier: Apache-2.0
//! 参数互斥与落树形制门单测（入口保留名、可选件链接、注入目录杂项）。

use std::fs;

use super::{cfg_of, fixture};
use crate::rr3_stage;

/// `--stage-only` 与 `--install-root` 混给是歧义，须点名拒（不静默忽略其一）。
#[test]
fn stage_only_install_root_exclusive() {
    let v = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let e = crate::rr3_pack_parse(&v(&[
        "--payload",
        "p",
        "--repo",
        "r",
        "--install-root",
        "t",
        "--stage-only",
    ]))
    .unwrap_err();
    assert!(
        e.contains("--stage-only 与 --install-root 互斥"),
        "混给须拒: {e}"
    );
}

/// entry 不得占用随装保留名（同名会在落树时覆盖 manifest/config，产出带病包）。
#[test]
fn entry_reserved_rejected() {
    for reserved in ["module.toml", "config.toml", "composite.toml", "atoms"] {
        let (payload, repo) = fixture();
        let manifest = payload.join("rr3-modules/rr3-act/manifest.toml");
        fs::write(
            &manifest,
            fs::read_to_string(&manifest)
                .unwrap()
                .replace("entry = \"rr3-act\"", &format!("entry = \"{reserved}\"")),
        )
        .unwrap();
        let (cfg, _) = cfg_of(&payload, &repo);
        let e = rr3_stage(&cfg).unwrap_err();
        assert!(
            e.contains("保留件") && e.contains(reserved),
            "保留名 {reserved} 须点名拒: {e}"
        );
    }
}

/// 可选随装件是符号链接时点名拒收（单 fd 无跟随复制原语，不静默跳过）。
#[test]
fn opt_symlink_rejected() {
    use std::os::unix::fs::symlink;
    let (payload, repo) = fixture();
    let outside = payload.parent().unwrap().join("outside-opt");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("config-esp32.toml"), "[evil]\n").unwrap();
    symlink(
        outside.join("config-esp32.toml"),
        repo.join("rock3-modules/rr3-act/config-esp32.toml"),
    )
    .unwrap();
    let (cfg, _) = cfg_of(&payload, &repo);
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(e.contains("config-esp32.toml"), "可选件链接须点名拒: {e}");
}

/// 注入目录只放模块子目录：混入普通文件点名拒收，不静默丢。
#[test]
fn payload_stray_rejected() {
    let (payload, repo) = fixture();
    fs::write(payload.join("rr3-modules/stray-note.txt"), "x").unwrap();
    let (cfg, _) = cfg_of(&payload, &repo);
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(
        e.contains("非目录条目") && e.contains("stray-note.txt"),
        "注入目录杂项须点名拒: {e}"
    );
}
