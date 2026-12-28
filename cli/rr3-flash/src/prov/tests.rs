// SPDX-License-Identifier: Apache-2.0
//! 首启供给文件测试：字段校验/原子写出/负例。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;
use std::path::{Path, PathBuf};

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

#[test]
fn prov_writes_valid_toml() {
    let dir = rr3_tmp("prov");
    let out = dir.join("rr3-provision.toml");
    let a = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
        "--json",
    ]);
    let out_json = rr3_cmd_provision(&a).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out_json).unwrap();
    assert_eq!(v["command"], "provision");
    assert_eq!(v["partition_injected"], false);
    let note = v["note"].as_str().unwrap_or_default();
    assert!(
        note.contains("供给文件已生成") && note.contains("分区注入未做"),
        "回执须显式标注分区注入未做: {note}"
    );
    let doc: toml::Value = toml::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(doc["sn"].as_str(), Some("SN0001"));
    assert_eq!(doc["schema_version"].as_str(), Some("1"));
}

#[test]
fn prov_rejects_bad_and_dry_run() {
    let dir = rr3_tmp("provbad");
    let out = dir.join("rr3-provision.toml");
    let a = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN 001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    let e = rr3_cmd_provision(&a).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(
        e.msg.contains("--sn") && e.msg.contains("形制非法"),
        "供给错误归因须点名具体字段与形制: {}",
        e.msg
    );
    let b = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
        "--dry-run",
    ]);
    let dry_out = rr3_cmd_provision(&b).unwrap();
    assert!(dry_out.contains("预检 PASS") && dry_out.contains("分区注入未做"));
    assert!(!out.exists());
}

#[test]
fn prov_rejects_bad_enum() {
    let dir = rr3_tmp("provenum");
    let out = dir.join("rr3-provision.toml");
    let a = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "unknown-sku",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(rr3_cmd_provision(&a).unwrap_err().code, RR3_USAGE);
    let b = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN0001",
        "--channel",
        "canary",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(rr3_cmd_provision(&b).unwrap_err().code, RR3_USAGE);
}

/// tmp 位预先被换成符号链接时绝不跟链写穿（独占建 create_new 拒链）：受害者保持
/// 原样、正档照常落盘——root 跑产线工具、输出目录在共享 /tmp 下的典型提权面。
#[cfg(unix)]
#[test]
fn prov_tmp_symlink_not_followed() {
    let dir = rr3_tmp("provlink");
    let out = dir.join("rr3-provision.toml");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "ORIGINAL").unwrap();
    std::os::unix::fs::symlink(&victim, dir.join("rr3-provision.toml.tmp")).unwrap();
    let a = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(rr3_cmd_provision(&a).is_ok());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "ORIGINAL");
    assert!(std::fs::read_to_string(&out).unwrap().contains("SN0001"));
    let mine = format!("rr3-provision.toml.{}.tmp", std::process::id());
    assert!(!dir.join(mine).exists(), "pid 唯一 tmp 不残留");
}

/// 固定名 `{out}.tmp` 被目录占据时不得卡死供给写入（S49-426）。
#[test]
fn prov_tmp_dir_collision() {
    let dir = rr3_tmp("provdir");
    let out = dir.join("rr3-provision.toml");
    std::fs::create_dir(dir.join("rr3-provision.toml.tmp")).unwrap();
    let a = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(rr3_cmd_provision(&a).is_ok());
    assert!(std::fs::read_to_string(&out).unwrap().contains("SN0001"));
}

/// R3-a1：SKU 合法集 = 装配单索引 profile ∪ 镜像清单目标集；无真值 SKU 拒收。
#[test]
fn prov_sku_union() {
    let skus = rr3_prov_skus();
    assert!(
        skus.iter().any(|s| s == "pi4b-solo"),
        "装配单 profile 须入集"
    );
    assert!(skus.iter().any(|s| s == "esp32-s3"), "镜像清单目标须入集");
    assert!(
        skus.iter().any(|s| s == "rk3566-zero3"),
        "R5-a 新增 rk3566-zero3 产品档须入集"
    );
    let dir = rr3_tmp("provsku");
    let out = dir.join("rr3-provision.toml");
    let a = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "esp32-s3",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(
        rr3_cmd_provision(&a).is_ok(),
        "清单目标 id 应被 SKU 合法集接受"
    );
    let b = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "ghost-sku",
        "--sn",
        "SN0001",
        "--channel",
        "stable",
        "--profile",
        "pi4b-solo",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(rr3_cmd_provision(&b).unwrap_err().code, RR3_USAGE);
}

fn rr3_fat_dev(dir: &Path) -> PathBuf {
    let img = dir.join("boot.fat");
    let mut f = std::fs::File::create(&img).unwrap();
    f.set_len(8 * 1024 * 1024).unwrap();
    let opts = fatfs::FormatVolumeOptions::new()
        .bytes_per_cluster(512)
        .fat_type(fatfs::FatType::Fat16);
    fatfs::format_volume(&mut f, opts).unwrap();
    f.sync_all().unwrap();
    img
}

/// R3-a2：pi4b/rk3566/k1/k3 供给直写设备 boot FAT 并回读；非 FAT 设备拒。
#[test]
fn prov_device_fat_inject() {
    let dir = rr3_tmp("provdev");
    let img = rr3_fat_dev(&dir);
    for target in ["pi4b", "rk3566", "k1", "k3"] {
        let a = rr3_args(&[
            "provision",
            "--target",
            target,
            "--sku",
            "pi4b-solo",
            "--sn",
            "SN0001",
            "--channel",
            "factory",
            "--profile",
            "pi4b-solo",
            "--device",
            img.to_str().unwrap(),
            "--json",
        ]);
        let j: serde_json::Value = serde_json::from_str(&rr3_cmd_provision(&a).unwrap()).unwrap();
        assert_eq!(j["partition_injected"], true, "{target}");
        assert_eq!(j["readback"], true, "{target}");
        assert_eq!(j["fs"], "vfat", "{target}");
    }
    let f = std::fs::File::open(&img).unwrap();
    let fs = fatfs::FileSystem::new(f, fatfs::FsOptions::new()).unwrap();
    let mut back = String::new();
    use std::io::Read;
    fs.root_dir()
        .open_file("rr3-provision.toml")
        .unwrap()
        .read_to_string(&mut back)
        .unwrap();
    assert!(back.contains("sn = \"SN0001\""), "{back}");
    let bad = dir.join("blank.bin");
    std::fs::write(&bad, vec![0u8; 4096]).unwrap();
    let b = rr3_args(&[
        "provision",
        "--target",
        "pi4b",
        "--sku",
        "pi4b-solo",
        "--sn",
        "SN0001",
        "--channel",
        "factory",
        "--profile",
        "pi4b-solo",
        "--device",
        bad.to_str().unwrap(),
    ]);
    assert_eq!(rr3_cmd_provision(&b).unwrap_err().code, RR3_FLASH);
}

/// R3-a2：host 配置树供给注入 + 回读不一致负例。
#[test]
fn prov_host_root_inject() {
    let dir = rr3_tmp("provroot");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let a = rr3_args(&[
        "provision",
        "--target",
        "host-distro",
        "--sku",
        "host-distro",
        "--sn",
        "SN0001",
        "--channel",
        "factory",
        "--profile",
        "pi4b-solo",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    let j: serde_json::Value = serde_json::from_str(&rr3_cmd_provision(&a).unwrap()).unwrap();
    assert_eq!(j["partition_injected"], true);
    assert_eq!(j["readback"], true);
    let path = root.join("etc/rockrobot3/rr3-provision.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("sn = \"SN0001\""));
    let e = rr3_prov_root_check(root.to_str().unwrap(), "tampered\n").unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("回读不一致"), "{}", e.msg);
}
