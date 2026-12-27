// SPDX-License-Identifier: Apache-2.0
//! ESP32 烧录适配测试（S43-1/2）：假 esptool 记录参数，覆盖模式与确认门。

use std::path::Path;

use super::*;
use crate::args::rr3_parse;
use crate::cmds::rr3_plan_make;
use crate::err::{RR3_MANIFEST, RR3_USAGE};
use crate::tests::{rr3_fixture, rr3_tmp};

fn rr3_fake(dir: &Path, log: &Path) -> String {
    let p = dir.join("fake-esptool");
    let body = format!(
        "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" > '{}'\nexit 0\n",
        log.display()
    );
    std::fs::write(&p, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mut perm = std::fs::metadata(&p).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&p, perm).unwrap();
    p.display().to_string()
}

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

#[test]
fn esp_flash_full_and_erase() {
    let dir = rr3_tmp("espflash");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let out = rr3_esp_flash_with(&tool, &p, &a).unwrap();
    assert_eq!(out.action, "write_flash");
    assert_eq!(out.chip, "esp32s3");
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("--chip esp32s3"));
    assert!(logged.contains("write_flash"));
    assert!(logged.contains("0x0"));
    assert!(
        logged.contains("/proc/self/fd/"),
        "工具须读同 inode fd 路径（防换包）: {logged}"
    );
    let a2 = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--port",
        "/dev/fake-esp",
        "--mode",
        "erase",
        "--yes",
        "--pubkey",
        &pubhex,
    ]);
    let p2 = rr3_plan_make(&a2).unwrap();
    let out2 = rr3_esp_flash_with(&tool, &p2, &a2).unwrap();
    assert_eq!(out2.action, "erase_flash");
    assert_eq!(out2.count, 0);
}

#[test]
fn esp_port_char_device_and_dash_rej() {
    let dir = rr3_tmp("espport");
    let file = dir.join("fake-tty");
    std::fs::write(&file, b"x").unwrap();
    assert!(
        !rr3_esp_dev_ok(file.to_str().unwrap()),
        "普通文件不得判为串口"
    );
    assert!(
        !rr3_esp_dev_ok("/nonexistent-tty"),
        "不存在路径不得判为串口"
    );
    assert!(rr3_esp_dev_ok("/dev/null"), "字符设备应通过形制判据");
    let a = rr3_args(&["flash", "--port", "-oProxyCommand=x", "--yes"]);
    let e = rr3_esp_port(&a).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(e.msg.contains("不得以 - 开头"), "{}", e.msg);
}

/// 清单验过后制品被换包：esptool 调用前同 fd 摘要复核须拒且零调用（旧实现只过形制门）。
#[test]
fn esp_tampered_art_rejected() {
    let dir = rr3_tmp("esptamper");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let img = crate::esp::rr3_art_path(&p.manifest, &p.manifest.artifacts[0]);
    let mut bytes = std::fs::read(&img).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(&img, &bytes).unwrap();
    let e = rr3_esp_flash_with(&tool, &p, &a).unwrap_err();
    assert_eq!(e.code, crate::err::RR3_INTEGRITY);
    assert!(e.msg.contains("校验失败"), "{}", e.msg);
    assert!(!log.exists(), "摘要不符拒前不得调用 esptool");
}

#[test]
fn esp_flash_requires_yes() {
    let dir = rr3_tmp("espno");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-classic", false);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-classic",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let e = rr3_esp_flash_with("esptool", &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
}

#[test]
fn esp_port_pick_fail_closed() {
    let one = rr3_esp_pick(&["/dev/a", "/dev/b"], |c| c == "/dev/a").unwrap();
    assert_eq!(one, "/dev/a");
    let e = rr3_esp_pick(&["/dev/a", "/dev/b"], |_| false).unwrap_err();
    assert!(e.msg.contains("未探测"), "{}", e.msg);
    let e = rr3_esp_pick(&["/dev/a", "/dev/b"], |_| true).unwrap_err();
    assert!(
        e.msg.contains("2 个候选串口") && e.msg.contains("拒绝猜测"),
        "{}",
        e.msg
    );
    let a = rr3_args(&["flash", "--port", "/dev/fake", "--yes"]);
    assert_eq!(rr3_esp_port(&a).unwrap(), "/dev/fake");
}

fn rr3_art_entry(dir: &Path, name: &str, kind: &str, file: &str, off: Option<&str>) -> String {
    let (h, s) = rr_ota::sign::rr3_image_digest(&dir.join(file)).unwrap();
    let sha = rr_ota::sign::rr3_hex_encode(&h);
    let mut out = format!(
        "[[artifacts]]\nname = \"{name}\"\nkind = \"{kind}\"\npath = \"{file}\"\nsha256 = \"{sha}\"\nsize = {s}\n"
    );
    if let Some(o) = off {
        out.push_str(&format!("offset = {o}\n"));
    }
    out
}

fn rr3_esp_arts(
    dir: &Path,
    target: &str,
    specs: &[(&str, &str, &str, Option<&str>)],
) -> std::path::PathBuf {
    let (mp, _) = rr3_fixture(dir, target, false);
    let arts: Vec<String> = specs
        .iter()
        .map(|(n, k, f, o)| rr3_art_entry(dir, n, k, f, *o))
        .collect();
    let text = std::fs::read_to_string(&mp).unwrap();
    let (head, rest) = text.split_once("[[artifacts]]").unwrap();
    let (_, tail) = rest.split_once("\n[partition_table]").unwrap();
    let body = arts.join("\n");
    std::fs::write(&mp, format!("{head}{body}\n[partition_table]\n{tail}")).unwrap();
    mp
}

#[test]
fn esp_app_offset_fail_closed() {
    let dir = rr3_tmp("espoff");
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let mp = rr3_esp_arts(&dir, "esp32-s3", &[("app", "flash-bin", "app.bin", None)]);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--mode",
        "app-only",
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let e = rr3_esp_flash_with(&tool, &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("缺 offset"), "{e:?}");
    assert!(!log.exists(), "拒写前不得调用 esptool");

    let mp0 = rr3_esp_arts(
        &dir,
        "esp32-s3",
        &[("app", "flash-bin", "app.bin", Some("0"))],
    );
    let a0 = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp0.to_str().unwrap(),
        "--mode",
        "app-only",
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--insecure-skip-verify",
    ]);
    let p0 = rr3_plan_make(&a0).unwrap();
    let e0 = rr3_esp_flash_with(&tool, &p0, &a0).unwrap_err();
    assert_eq!(e0.code, RR3_MANIFEST);
    assert!(e0.msg.contains("不得为 0x0"), "{e0:?}");
    assert!(!log.exists(), "拒写前不得调用 esptool");
}

#[test]
fn esp_full_app_kind_offset_zero_rej() {
    let dir = rr3_tmp("espfullapp0");
    let mp = rr3_esp_arts(
        &dir,
        "esp32-s3",
        &[
            ("boot", "bootloader", "app.bin", Some("0x1000")),
            ("app", "app", "app.bin", Some("0")),
        ],
    );
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let e = rr3_esp_flash_with(&tool, &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("不得为 0x0"), "{e:?}");
    assert!(!log.exists(), "拒写前不得调用 esptool");
}

#[test]
fn esp_app_mode_prefers_app_kind() {
    let dir = rr3_tmp("espapppref");
    std::fs::write(dir.join("app2.bin"), b"rockrobot3-app2-payload").unwrap();
    let mp = rr3_esp_arts(
        &dir,
        "esp32-s3",
        &[
            ("flashbin", "flash-bin", "app.bin", Some("0x10000")),
            ("app2", "app", "app2.bin", Some("0x20000")),
        ],
    );
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--mode",
        "app-only",
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let out = rr3_esp_flash_with(&tool, &p, &a).unwrap();
    assert_eq!(out.count, 1);
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(
        logged.contains("0x20000") && !logged.contains("0x10000"),
        "{logged}"
    );
}

#[test]
fn esp_full_without_merged_requires_offset() {
    let dir = rr3_tmp("espfulloff");
    let mp = rr3_esp_arts(
        &dir,
        "esp32-s3",
        &[
            ("boot", "bootloader", "app.bin", Some("0x1000")),
            ("app", "flash-bin", "app.bin", None),
        ],
    );
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--port",
        "/dev/fake-esp",
        "--yes",
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let e = rr3_esp_flash_with(&tool, &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("缺 offset"), "{e:?}");
    assert!(!log.exists());
}
