// SPDX-License-Identifier: Apache-2.0
//! 生成器形状用例：模块骨架与原子件五件套的落盘成员/内容判据（临时根隔离）。
//!
//! 每个用例在 `std::env::temp_dir()` 下建 pid 唯一的根，只断言"生成器产出
//! 什么"；消费侧（装载/门禁）的形状判据不在此处重复。

use rr3_mkmod::rr3_mkmod_generate;
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    // 掺入进程 id，使并发运行的测试进程（同一 tag）不会互相覆盖临时根目录
    let p = std::env::temp_dir().join(format!("rr3-mkmod-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// 把真实契约目录软接进临时根，让生成物能做交叉校验（Windows 无软链接 → 复制）
fn with_contract(root: &Path) {
    let contracts = root.join("rock3-contracts/messaging");
    std::fs::create_dir_all(&contracts).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../rock3-contracts/messaging/topics.toml"),
        contracts.join("topics.toml"),
    )
    .unwrap();
}

#[test]
fn rr3_rej_bad_name() {
    let root = tmp("bad");
    // 方案 §4：manifest.name 必须匹配 ^rr3-[a-z]+$，词干只许小写字母
    for n in [
        "Sense",
        "rr3-",
        "rr3-a-b",
        "mod_audio",
        "rr3-demo2",
        "rr3-1x",
    ] {
        assert!(
            matches!(
                rr3_mkmod_generate(n, &root),
                Err(rr3_mkmod::Rr3MkmodError::InvalidName(_))
            ),
            "{n} 必须被拒"
        );
    }
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn rr3_mkmod_ten_files() {
    let root = tmp("files");
    with_contract(&root);
    let made = rr3_mkmod_generate("rr3-demo", &root).expect("生成失败");
    let names: Vec<String> = made
        .iter()
        .map(|p| {
            p.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    for want in [
        "rr3-demo/module.toml",
        "rr3-demo/config.toml",
        "rr3-demo/Cargo.toml",
        "rr3-demo/src/main.rs",
        "rr3-demo/src/app/mod.rs",
        "rr3-demo/src/domain/mod.rs",
        "rr3-demo/src/ports/mod.rs",
        "rr3-demo/src/adapters/mod.rs",
        "rr3-demo/src/rpc/mod.rs",
        "rr3-demo/README.md",
    ] {
        assert!(
            names.iter().any(|n| n == want),
            "缺少 {want}，实际 {names:?}"
        );
    }
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn rr3_passes_contract() {
    let root = tmp("manifest");
    with_contract(&root);
    rr3_mkmod_generate("rr3-tmpdemo", &root).unwrap();
    let report = rr_registry::rr3_manifest_gate(&root.join("rr3-tmpdemo/module.toml"));
    assert!(
        report.ok(),
        "生成的 manifest 必须直接合规: {:?}",
        report.errors
    );
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn rr3_refuses_dir() {
    let root = tmp("dup");
    with_contract(&root);
    rr3_mkmod_generate("rr3-demo", &root).unwrap();
    assert!(matches!(
        rr3_mkmod_generate("rr3-demo", &root),
        Err(rr3_mkmod::Rr3MkmodError::AlreadyExists(_))
    ));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn rr3_ok_mft_fields() {
    let root = tmp("short");
    with_contract(&root);
    rr3_mkmod_generate("arm", &root).unwrap();
    let text = std::fs::read_to_string(root.join("rr3-arm/module.toml")).unwrap();
    assert!(text.contains("name = \"rr3-arm\""), "{text}");
    assert!(text.contains("type = \"module\""), "{text}");
    assert!(text.contains("lang = \"rust\""), "{text}");
    assert!(text.contains("schema_version = 1"), "{text}");
    assert!(text.contains("watchdog_timeout_ms = 10000"), "{text}");
    std::fs::remove_dir_all(&root).ok();
}
