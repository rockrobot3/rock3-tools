// SPDX-License-Identifier: Apache-2.0
//! rr3-flash 契约/参数/清单验签/计划与退出码测试（S42-1/2）。

use std::path::{Path, PathBuf};

use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value as Json;

use super::rr3_dispatch;
use crate::args::rr3_parse;
use crate::block::*;
use crate::err::*;
use crate::targets::{rr3_contract_doc, rr3_targets};

fn rr3_run(args: &[&str]) -> Result<String, Rr3Err> {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let a = rr3_parse(&argv)?;
    rr3_dispatch(&a)
}

pub(crate) fn rr3_tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr3-flash-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub(crate) fn rr3_fixture(dir: &Path, target: &str, tamper: bool) -> (PathBuf, String) {
    let img = dir.join("app.bin");
    let data = if tamper {
        b"tampered-image".as_slice()
    } else {
        b"rockrobot3-image-payload".as_slice()
    };
    std::fs::write(&img, data).unwrap();
    let (hash, size) = rr_ota::sign::rr3_image_digest(&img).unwrap();
    let sha = rr_ota::sign::rr3_hex_encode(&hash);
    let sk = SigningKey::from_bytes(&[7u8; 32]);
    let kid =
        rr_ota::sign::rr3_hex_encode(&rr_ota::sign::rr3_key_id(&sk.verifying_key().to_bytes()));
    let zero = "0".repeat(64);
    let raw = format!(
        "schema_version = 1\nschema = \"image-manifest\"\nproduct = \"rockrobot3\"\n\
target = \"{target}\"\nsku = \"test-sku\"\nversion = \"0.0.8\"\nsource_commit = \"deadbeef\"\n\
features = [\"dialog\"]\nbuilt_at = \"2026-12-23T00:00:00Z\"\nprovision_schema = \"1\"\n\
min_flasher_version = \"0.1.0\"\n\n[toolchain]\nflasher = \"esptool\"\nversion = \"4.8.1\"\n\n\
[[artifacts]]\nname = \"app\"\nkind = \"flash-bin\"\npath = \"app.bin\"\nsha256 = \"{sha}\"\n\
size = {size}\noffset = 0\n\n[partition_table]\npath = \"partitions.csv\"\nsha256 = \"{zero}\"\n\n\
[signing]\nkey_id = \"{kid}\"\nalgorithm = \"ed25519\"\nsignature = \"\"\n\n\
[verify]\nboot_markers = [\"RockRobot3 boot\"]\nnegative_markers = [\"Kernel panic\"]\n\
timeout_s = 90\nsmoke_profile = \"health-status\"\n"
    );
    let sig = rr_ota::sign::rr3_hex_encode(&sk.sign(raw.as_bytes()).to_bytes());
    let signed = raw.replacen("signature = \"\"", &format!("signature = \"{sig}\""), 1);
    let mp = dir.join("image-manifest.toml");
    std::fs::write(&mp, signed).unwrap();
    let pubhex = rr_ota::sign::rr3_hex_encode(&sk.verifying_key().to_bytes());
    (mp, pubhex)
}

#[test]
fn contract_codes() {
    let doc = rr3_contract_doc().unwrap();
    let codes = doc.get("exit_codes").and_then(|v| v.as_table()).unwrap();
    let pairs = [
        ("ok", RR3_OK),
        ("usage", RR3_USAGE),
        ("manifest", RR3_MANIFEST),
        ("integrity", RR3_INTEGRITY),
        ("target", RR3_TARGET),
        ("flash", RR3_FLASH),
        ("verify_boot", RR3_VERIFY_BOOT),
        ("permission", RR3_PERMISSION),
        ("unsupported", RR3_UNSUPPORTED),
    ];
    for (k, v) in pairs {
        assert_eq!(
            codes.get(k).and_then(|v| v.as_integer()),
            Some(i64::from(v)),
            "{k}"
        );
    }
    let list = rr3_targets().unwrap();
    assert_eq!(list.len(), 7);
    assert!(list.iter().any(|t| t.id == "esp32-s3"));
    assert!(list.iter().any(|t| t.id == "host-distro"));
}

#[test]
fn args_reject_bad() {
    assert_eq!(rr3_run(&["verify"]).unwrap_err().code, RR3_USAGE);
    assert_eq!(rr3_run(&["verify", "--nope"]).unwrap_err().code, RR3_USAGE);
    assert_eq!(
        rr3_run(&["verify", "--artifact"]).unwrap_err().code,
        RR3_USAGE
    );
    assert_eq!(rr3_run(&["unknown-cmd"]).unwrap_err().code, RR3_USAGE);
}

#[test]
fn targets_doctor() {
    let t: Json = serde_json::from_str(&rr3_run(&["targets", "--json"]).unwrap()).unwrap();
    assert_eq!(t["targets"].as_array().unwrap().len(), 7);
    let d: Json = serde_json::from_str(&rr3_run(&["doctor", "--json"]).unwrap()).unwrap();
    assert_eq!(d["ok"], true);
    assert_eq!(d["command"], "doctor");
    assert!(d["targets"]
        .as_array()
        .unwrap()
        .contains(&Json::from("pi4b")));
}

#[test]
fn verify_signed_bad() {
    let dir = rr3_tmp("verify");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let out = rr3_run(&[
        "verify",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--json",
    ])
    .unwrap();
    let v: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["artifacts"].as_array().unwrap().len(), 1);
    let img = dir.join("app.bin");
    let mut data = std::fs::read(&img).unwrap();
    data.push(0xff);
    std::fs::write(&img, data).unwrap();
    let e = rr3_run(&[
        "verify",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ])
    .unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
}

fn rr3_blank_sig(mp: &Path) {
    let text = std::fs::read_to_string(mp).unwrap();
    let out = text
        .lines()
        .map(|l| {
            if l.starts_with("signature = ") {
                "signature = \"\""
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(mp, format!("{out}\n")).unwrap();
}

#[test]
fn verify_unsigned() {
    let dir = rr3_tmp("unsigned");
    let (mp, _) = rr3_fixture(&dir, "esp32-s3", false);
    rr3_blank_sig(&mp);
    let e = rr3_run(&["verify", "--artifact", mp.to_str().unwrap()]).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    let ok = rr3_run(&[
        "verify",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
        "--json",
    ])
    .unwrap();
    assert!(ok.contains("insecure-skip-verify"));
}

#[test]
fn verify_sign_before_art() {
    let dir = rr3_tmp("signfirst");
    let (mp, _) = rr3_fixture(&dir, "esp32-s3", false);
    rr3_blank_sig(&mp);
    std::fs::remove_file(dir.join("app.bin")).unwrap();
    let e = rr3_run(&["verify", "--artifact", mp.to_str().unwrap()]).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(
        e.msg.contains("清单未签名"),
        "验签须先于制品读取（未签清单不得触达制品路径）: {}",
        e.msg
    );
}

#[test]
fn plan_check_only() {
    let dir = rr3_tmp("plan");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let m = mp.to_str().unwrap();
    let out = rr3_run(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        m,
        "--pubkey",
        &pubhex,
        "--json",
    ])
    .unwrap();
    let v: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(v["ok"], true);
    assert!(v["steps"].as_array().unwrap().len() >= 2);
    let e = rr3_run(&[
        "plan",
        "--target",
        "pi4b",
        "--artifact",
        m,
        "--pubkey",
        &pubhex,
    ])
    .unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    let bad_mode = rr3_run(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        m,
        "--mode",
        "bogus",
        "--pubkey",
        &pubhex,
    ])
    .unwrap_err();
    assert_eq!(bad_mode.code, RR3_TARGET);
    let flash_ok = rr3_run(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        m,
        "--check-only",
        "--pubkey",
        &pubhex,
        "--json",
    ])
    .unwrap();
    assert!(flash_ok.contains("check_only"));
    let flash = rr3_run(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        m,
        "--pubkey",
        &pubhex,
    ])
    .unwrap_err();
    assert_eq!(flash.code, RR3_USAGE);
    assert_eq!(
        rr3_run(&["backup", "--target", "pi4b"]).unwrap_err().code,
        RR3_UNSUPPORTED
    );
}

#[test]
fn manifest_missing() {
    let dir = rr3_tmp("badmanifest");
    let mp = dir.join("image-manifest.toml");
    std::fs::write(&mp, "schema_version = 1\nschema = \"image-manifest\"\n").unwrap();
    let e = rr3_run(&["verify", "--artifact", mp.to_str().unwrap()]).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
}

fn rr3_btmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr3-block-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn rr3_fake(root: &Path, name: &str, sectors: u64, removable: bool) -> (PathBuf, PathBuf, PathBuf) {
    let dev = root.join(name);
    let sys = root.join("sys").join(name);
    std::fs::create_dir_all(sys.join("queue")).unwrap();
    std::fs::write(sys.join("size"), format!("{sectors}\n")).unwrap();
    std::fs::write(sys.join("queue/logical_block_size"), "512\n").unwrap();
    std::fs::write(sys.join("removable"), if removable { "1\n" } else { "0\n" }).unwrap();
    std::fs::write(&dev, vec![0xAAu8; (sectors * 512) as usize]).unwrap();
    let mounts = root.join("mounts");
    std::fs::write(&mounts, "/dev/mmcblk0p2 / ext4 rw 0 0\n").unwrap();
    (dev, root.join("sys"), mounts)
}

fn rr3_view<'a>(sys: &'a Path, mounts: &'a Path) -> Rr3SysView<'a> {
    Rr3SysView {
        sys_root: sys,
        mounts,
    }
}

#[test]
fn block_contract() {
    let doc = rr3_contract_doc().unwrap();
    let b = doc.get("block").and_then(|v| v.as_table()).unwrap();
    assert_eq!(
        b.get("refuse_system_disk").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        b.get("require_removable").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        b.get("require_confirm").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        b.get("chunk_bytes").and_then(|v| v.as_integer()),
        Some(RR3_CHUNK_BYTES as i64)
    );
    assert_eq!(
        b.get("verify_readback").and_then(|v| v.as_bool()),
        Some(true)
    );
}

#[test]
fn block_names() {
    assert_eq!(rr3_base_name(Path::new("/dev/sda1")), "sda");
    assert_eq!(rr3_base_name(Path::new("/dev/sda")), "sda");
    assert_eq!(rr3_base_name(Path::new("/dev/mmcblk0p2")), "mmcblk0");
    assert_eq!(rr3_base_name(Path::new("/dev/mmcblk0")), "mmcblk0");
    assert_eq!(rr3_base_name(Path::new("/dev/nvme0n1p3")), "nvme0n1");
    assert_eq!(rr3_base_name(Path::new("/dev/nvme0n1")), "nvme0n1");
}

#[test]
fn block_write() {
    let root = rr3_btmp("write");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert_eq!(info.size, 4096);
    assert!(info.removable && !info.system);
    assert!(rr3_dev_ok(&dev) && !rr3_dev_ok(&root) && !rr3_dev_ok(&root.join("nope")));
    let img = root.join("app.bin");
    let data: Vec<u8> = (0..100u8).collect();
    std::fs::write(&img, &data).unwrap();
    let (sha, len) = rr3_block_write(&info, &img, 0, false, true).unwrap();
    assert_eq!(len, 100);
    assert_eq!(sha.len(), 64);
    let back = std::fs::read(&dev).unwrap();
    assert_eq!(&back[..100], &data[..]);
    assert_eq!(back[100], 0xAA);
}

#[test]
fn block_refuse_sys() {
    let root = rr3_btmp("system");
    let (dev, sys, mounts) = rr3_fake(&root, "mmcblk0p2", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert!(info.system);
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let before = std::fs::read(&dev).unwrap();
    let e = rr3_block_write(&info, &img, 0, true, true).unwrap_err();
    assert_eq!(e.code, RR3_PERMISSION);
    assert_eq!(std::fs::read(&dev).unwrap(), before);
}

#[test]
fn block_refuse_fixed() {
    let root = rr3_btmp("fixed");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, false);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert!(!info.removable);
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let e = rr3_block_write(&info, &img, 0, false, true).unwrap_err();
    assert_eq!(e.code, RR3_PERMISSION);
    let big = root.join("big.bin");
    std::fs::write(&big, vec![1u8; 8192]).unwrap();
    let e = rr3_block_write(&info, &big, 0, true, true).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert_eq!(std::fs::read(&dev).unwrap(), vec![0xAAu8; 4096]);
}

#[test]
fn block_offset() {
    let root = rr3_btmp("offset");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let e = rr3_block_write(&info, &img, 4090, false, true).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    let e = rr3_block_write(&info, &root.join("missing.bin"), 0, false, true).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
}
