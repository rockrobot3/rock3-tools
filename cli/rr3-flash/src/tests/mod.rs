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

mod block;
mod manifest;
mod ota;
mod verify;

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
    let kind = if target.starts_with("esp32") {
        "flash-bin"
    } else {
        "merged"
    };
    let raw = format!(
        "schema_version = 1\nschema = \"image-manifest\"\nproduct = \"rockrobot3\"\n\
target = \"{target}\"\nsku = \"test-sku\"\nversion = \"0.0.8\"\nsource_commit = \"deadbeef\"\n\
features = [\"dialog\"]\nbuilt_at = \"2026-12-23T00:00:00Z\"\nprovision_schema = \"1\"\n\
min_flasher_version = \"0.1.0\"\n\n[toolchain]\nflasher = \"esptool\"\nversion = \"4.8.1\"\n\n\
[[artifacts]]\nname = \"app\"\nkind = \"{kind}\"\npath = \"app.bin\"\nsha256 = \"{sha}\"\n\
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
    let e = rr3_run(&["flash", "--target", "--yes"]).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(e.msg.contains("--target 缺参数值"), "{e:?}");
    let e = rr3_run(&["verify", "--pubkey", "--report", "x"]).unwrap_err();
    assert!(e.msg.contains("--pubkey 缺参数值"), "{e:?}");
    let e = rr3_run(&["flash", "--sn", "--dryrun", "--yes"]).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(
        e.msg.contains("--sn 缺参数值"),
        "拼错的开关不得被吞成参数值: {e:?}"
    );
    let e = rr3_run(&["verify", "--artifact", ""]).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(e.msg.contains("--artifact 缺参数值"), "{e:?}");
    let e = rr3_run(&[
        "flash", "--target", "esp32-s3", "--target", "rk3566", "--yes",
    ])
    .unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(e.msg.contains("--target 重复"), "{e:?}");
    let e = rr3_run(&["flash", "--yes", "--yes"]).unwrap_err();
    assert!(e.msg.contains("--yes 重复"), "{e:?}");
    assert_eq!(rr3_run(&["unknown-cmd"]).unwrap_err().code, RR3_USAGE);
    let e = rr3_run(&["doctor", "extra"]).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(
        e.msg.contains("多余的位置参数"),
        "多余位置参不得静默忽略: {e:?}"
    );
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
    // 无执行位的同名文件不得算工具就绪（PATH 里有空壳会误导预检）
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rr3-flash-exec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rkdeveloptool");
        std::fs::write(&p, "x").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!crate::cmds::rr3_exec_file(&p), "无执行位不得算就绪");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(crate::cmds::rr3_exec_file(&p), "有执行位才算就绪");
        let _ = std::fs::remove_dir_all(&dir);
    }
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

/// 64 字符公钥文件路径不得被当 hex 串（旧判只看长度，合法长路径验签被误拒）。
#[test]
fn verify_pubkey_path_64() {
    let dir = rr3_tmp("pk64");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let short = PathBuf::from("/tmp").join(format!("p{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&short);
    std::fs::create_dir_all(&short).unwrap();
    let mut p = short.join("k");
    while p.to_str().unwrap().len() < 64 {
        let name = format!("{}x", p.file_name().unwrap().to_str().unwrap());
        p = short.join(name);
    }
    assert_eq!(p.to_str().unwrap().len(), 64);
    std::fs::write(&p, &pubhex).unwrap();
    let out = rr3_run(&[
        "verify",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        p.to_str().unwrap(),
        "--json",
    ])
    .unwrap();
    let v: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(v["ok"], true);
    let _ = std::fs::remove_dir_all(&short);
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
        RR3_USAGE,
        "R3-a2 起 pi4b 备份已实现，缺 --device 应归 usage"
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

/// 清单/公钥路径为非普通文件（FIFO）须立即拒，不得阻塞 verify/plan/flash。
#[cfg(unix)]
#[test]
fn read_cap_fifo_rejected() {
    let dir = rr3_tmp("fifo");
    let p = dir.join("image-manifest.toml");
    let ok = std::process::Command::new("mkfifo")
        .arg(&p)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let path = p.clone();
    std::thread::spawn(move || {
        let _ = tx.send(crate::manifest::rr3_read_cap(&path, 4096));
    });
    let got = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("FIFO 清单读不得阻塞");
    let e = got.expect_err("FIFO 必须拒读");
    assert!(e.contains("不是普通文件"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 清单/公钥等读面为符号链接须拒：不跟链读穿目标文件（与条目1089 同口径）。
#[cfg(unix)]
#[test]
fn read_cap_link_rejected() {
    let dir = rr3_tmp("linkcap");
    let victim = dir.join("victim.toml");
    let link = dir.join("manifest.toml");
    std::fs::write(&victim, "x = 1\n").unwrap();
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let e = crate::manifest::rr3_read_cap(&link, 4096).unwrap_err();
    assert!(e.contains("不是普通文件"), "{e}");
    assert!(e.contains("符号链接"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}
