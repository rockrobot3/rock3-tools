// SPDX-License-Identifier: Apache-2.0
//! RK maskrom 适配测试：假 USB sysfs 与假 rkdeveloptool 覆盖 full/erase/多设备拒绝。

use super::*;
use crate::args::rr3_parse;
use crate::cmds::rr3_plan_make;
use crate::tests::{rr3_fixture, rr3_tmp};
use std::os::unix::fs::PermissionsExt;

mod exec;

fn rr3_rk_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_rk_view(dir: &Path, devs: &[(&str, &str)]) -> RkUsbView {
    let root = dir.join("usb");
    for (i, (pid, bcd)) in devs.iter().enumerate() {
        let d = root.join(format!("1-{}", i + 1));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("idVendor"), "2207\n").unwrap();
        std::fs::write(d.join("idProduct"), format!("{pid}\n")).unwrap();
        std::fs::write(d.join("bcdUSB"), format!("{bcd}\n")).unwrap();
        std::fs::write(d.join("busnum"), "1\n").unwrap();
        std::fs::write(d.join("devnum"), format!("{}\n", i + 2)).unwrap();
    }
    RkUsbView { root }
}

fn rr3_rk_tool(dir: &Path) -> (String, PathBuf) {
    let log = dir.join("rk.log");
    let tool = dir.join("rkdeveloptool");
    std::fs::write(
        &tool,
        format!("#!/bin/sh\necho \"$@\" >> {}\nexit 0\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    (tool.to_string_lossy().to_string(), log)
}

fn rr3_rk_plan(dir: &Path) -> Rr3Plan {
    let (mp, pubhex) = rr3_fixture(dir, "rk3566", false);
    let a = rr3_rk_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let mut p = rr3_plan_make(&a).unwrap();
    let mut loader = p.manifest.artifacts[0].clone();
    loader.name = "loader.bin".into();
    loader.kind = "loader".into();
    p.manifest.artifacts.push(loader);
    p
}

/// RK full 计划步骤须与实际 wire 动作一致：db → wl 0 merged → rd → verify-boot。
#[test]
fn plan_rk_steps_match_wire() {
    let dir = rr3_tmp("planrk");
    let (mp, pubhex) = rr3_fixture(&dir, "rk3566", false);
    let a = rr3_rk_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let acts: Vec<&str> = p
        .steps
        .iter()
        .map(|s| s["action"].as_str().unwrap())
        .collect();
    assert_eq!(acts, ["db", "write", "reset", "verify-boot"]);
    let d = p.steps[1]["detail"].as_str().unwrap();
    assert!(
        d.contains("rkdeveloptool wl 0") && d.contains("kind=merged"),
        "{d}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 块设备目标未实现 NVS 保留，preserve-nvs 须在计划门即拒，不得按整盘覆盖执行。
#[test]
fn plan_pi4b_preserve_rej() {
    let dir = rr3_tmp("planpi");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let a = rr3_rk_args(&[
        "plan",
        "--target",
        "pi4b",
        "--mode",
        "preserve-nvs",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let e = match rr3_plan_make(&a) {
        Ok(_) => panic!("preserve-nvs 须在计划门即拒"),
        Err(e) => e,
    };
    assert_eq!(e.code, crate::err::RR3_TARGET);
    assert!(e.msg.contains("preserve-nvs"), "{}", e.msg);
    let _ = std::fs::remove_dir_all(&dir);
}

/// USB 设备目录不可读须点名扫描失败，不得误报"未发现设备"。
#[test]
fn rk_dir_err_reported() {
    let dir = rr3_tmp("rkdirerr");
    let root = dir.join("usb");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o300)).unwrap();
    let view = RkUsbView { root: root.clone() };
    let e = rr3_rk_pick(&view).map(|_| ()).unwrap_err();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(e.code, RR3_TARGET);
    assert!(e.msg.contains("扫描 Rockchip 设备失败"), "{}", e.msg);
    assert!(e.msg.contains("读 USB 设备目录"), "{}", e.msg);
    assert!(
        !e.msg.contains("未发现 Rockchip"),
        "不得误报未发现设备: {}",
        e.msg
    );
}

#[test]
fn rk_full_writes_loader_image_reset() {
    let dir = rr3_tmp("rkfull");
    let p = rr3_rk_plan(&dir);
    let view = rr3_rk_view(&dir, &[("350a", "2.00")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes", "--json"]);
    let out = rr3_rk_flash_with(&tool, &view, &p, &a).unwrap();
    assert!(out.contains("\"adapter\":\"rkdeveloptool\""));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("db ") && calls.contains("wl 0 "));
    assert!(
        calls.contains("/proc/self/fd/"),
        "工具须读同 inode fd 路径（防换包）: {calls}"
    );
    assert!(
        calls.lines().any(|l| l == "rd"),
        "须用 rkdeveloptool rd: {calls}"
    );
}

/// 清单验过后制品被换包：烧录前同 fd 摘要复核须拒且零调用（旧实现只过普通文件门）。
#[test]
fn rk_tampered_image_rejected() {
    let dir = rr3_tmp("rktamper");
    let p = rr3_rk_plan(&dir);
    let img = crate::esp::rr3_art_path(&p.manifest, &p.manifest.artifacts[0]);
    let mut bytes = std::fs::read(&img).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(&img, &bytes).unwrap();
    let view = rr3_rk_view(&dir, &[("350a", "2.00")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    let e = rr3_rk_flash_with(&tool, &view, &p, &a).unwrap_err();
    assert_eq!(e.code, crate::err::RR3_INTEGRITY);
    assert!(e.msg.contains("校验失败"), "{}", e.msg);
    assert!(!log.exists(), "摘要不符拒前不得调用 rkdeveloptool");
}

#[test]
fn rk_full_loader_skips_db() {
    let dir = rr3_tmp("rkfullld");
    let p = rr3_rk_plan(&dir);
    let view = rr3_rk_view(&dir, &[("350a", "2.01")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    rr3_rk_flash_with(&tool, &view, &p, &a).unwrap();
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("wl 0 "));
    assert!(
        calls.lines().any(|l| l == "rd"),
        "须用 rkdeveloptool rd: {calls}"
    );
    assert!(!calls.contains("db "), "loader 模式不应重复 db: {calls}");
}

#[test]
fn rk_erase_and_refuse_multi() {
    let dir = rr3_tmp("rkerase");
    let mut p = rr3_rk_plan(&dir);
    p.mode = "erase".into();
    let view = rr3_rk_view(&dir, &[("350a", "2.00"), ("350a", "2.01")]);
    let (tool, _) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    assert_eq!(
        rr3_rk_flash_with(&tool, &view, &p, &a).unwrap_err().code,
        RR3_TARGET
    );
    let one = rr3_rk_view(&dir.join("one"), &[("350a", "2.01")]);
    let out = rr3_rk_flash_with(&tool, &one, &p, &a).unwrap();
    assert!(out.contains("action=erase"));
}

#[test]
fn rk_erase_maskrom_needs_loader() {
    let dir = rr3_tmp("rkerasemd");
    let mut p = rr3_rk_plan(&dir);
    p.mode = "erase".into();
    let view = rr3_rk_view(&dir, &[("350a", "2.00")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--mode", "erase", "--yes"]);
    let out = rr3_rk_flash_with(&tool, &view, &p, &a).unwrap();
    assert!(out.contains("action=erase"));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("db ") && calls.contains("ef"));
    assert!(
        calls.lines().any(|l| l == "rd"),
        "须用 rkdeveloptool rd: {calls}"
    );

    let dir2 = rr3_tmp("rkerasemd2");
    let (mp, _) = rr3_fixture(&dir2, "rk3566", false);
    let text = std::fs::read_to_string(&mp)
        .unwrap()
        .replace("kind = \"merged\"", "kind = \"distro-bundle\"");
    std::fs::write(&mp, text).unwrap();
    let a2 = rr3_rk_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp.to_str().unwrap(),
        "--mode",
        "erase",
        "--insecure-skip-verify",
    ]);
    let mut p2 = rr3_plan_make(&a2).unwrap();
    p2.mode = "erase".into();
    let view2 = rr3_rk_view(&dir2, &[("350a", "2.00")]);
    let (tool2, log2) = rr3_rk_tool(&dir2);
    let f2 = rr3_rk_args(&["flash", "--target", "rk3566", "--mode", "erase", "--yes"]);
    let e = rr3_rk_flash_with(&tool2, &view2, &p2, &f2).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("loader"), "{}", e.msg);
    assert!(!log2.exists(), "缺 loader 拒写前不得调用 rkdeveloptool");
}

/// 非磁盘镜像制品（distro-bundle）不得喂给 rkdeveloptool wl（拒写且零调用）。
#[test]
fn rk_reject_non_image_kind() {
    let dir = rr3_tmp("rkkind");
    let (mp, _) = rr3_fixture(&dir, "rk3566", false);
    let text = std::fs::read_to_string(&mp)
        .unwrap()
        .replace("kind = \"merged\"", "kind = \"distro-bundle\"");
    std::fs::write(&mp, text).unwrap();
    let a = rr3_rk_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let view = rr3_rk_view(&dir, &[("350a", "2.00")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let f = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    let e = rr3_rk_flash_with(&tool, &view, &p, &f).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(
        e.msg.contains("kind=merged") && e.msg.contains("distro-bundle"),
        "{e:?}"
    );
    assert!(!log.exists(), "拒写前不得调用 rkdeveloptool");
}

/// 擦除模式不依赖磁盘镜像制品（无 merged 清单仍可 ef+reset）。
#[test]
fn rk_erase_without_image_kind() {
    let dir = rr3_tmp("rkerasekind");
    let (mp, _) = rr3_fixture(&dir, "rk3566", false);
    let text = std::fs::read_to_string(&mp)
        .unwrap()
        .replace("kind = \"merged\"", "kind = \"distro-bundle\"");
    std::fs::write(&mp, text).unwrap();
    let a = rr3_rk_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp.to_str().unwrap(),
        "--mode",
        "erase",
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let view = rr3_rk_view(&dir, &[("350a", "2.01")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let f = rr3_rk_args(&["flash", "--target", "rk3566", "--mode", "erase", "--yes"]);
    let out = rr3_rk_flash_with(&tool, &view, &p, &f).unwrap();
    assert!(out.contains("action=erase"));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("ef"));
    assert!(
        calls.lines().any(|l| l == "rd"),
        "须用 rkdeveloptool rd: {calls}"
    );
}

/// 模式判定按 rkdeveloptool 同源口径读 bcdUSB 奇偶位，不得按 PID 猜：
/// 同一 PID 350a 在 2.00 为 maskrom（须先 db）、2.01 为 loader（不重复 db）。
#[test]
fn rk_kind_by_bcdusb_not_pid() {
    let dir = rr3_tmp("rkbcd");
    let p = rr3_rk_plan(&dir);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    let mk = rr3_rk_view(&dir.join("mk"), &[("350a", "2.00")]);
    rr3_rk_flash_with(&tool, &mk, &p, &a).unwrap();
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("db "),
        "bcdUSB 2.00 判 maskrom，须先 db: {calls}"
    );
    std::fs::remove_file(&log).unwrap();
    let ld = rr3_rk_view(&dir.join("ld"), &[("350a", "2.01")]);
    rr3_rk_flash_with(&tool, &ld, &p, &a).unwrap();
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(
        !calls.contains("db "),
        "bcdUSB 2.01 判 loader，不应重复 db: {calls}"
    );
}

/// maskrom 的 loader 制品在 db 前须过同 fd 普通文件形制门：符号链接拒且零调用。
#[test]
fn rk_loader_symlink_rejected() {
    let dir = rr3_tmp("rkldlink");
    let mut p = rr3_rk_plan(&dir);
    let real = dir.join("real-loader.bin");
    std::fs::write(&real, b"loader").unwrap();
    let link = dir.join("loader-link.bin");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let lart = p
        .manifest
        .artifacts
        .iter_mut()
        .find(|a| a.kind == "loader")
        .unwrap();
    lart.path = "loader-link.bin".into();
    let view = rr3_rk_view(&dir, &[("350a", "2.00")]);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    let e = rr3_rk_flash_with(&tool, &view, &p, &a).unwrap_err();
    assert_eq!(e.code, crate::err::RR3_INTEGRITY);
    assert!(e.msg.contains("RK loader"), "{}", e.msg);
    assert!(!log.exists(), "loader 符号链接拒前不得调用 rkdeveloptool");
}

/// bcdUSB 缺失/非法不得猜模式（跳过 db 的代价是 maskrom 写盘必败）。
#[test]
fn rk_missing_bcdusb_rejected() {
    let dir = rr3_tmp("rknobcd");
    let root = dir.join("usb");
    let d = root.join("1-1");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("idVendor"), "2207\n").unwrap();
    std::fs::write(d.join("idProduct"), "350a\n").unwrap();
    std::fs::write(d.join("busnum"), "1\n").unwrap();
    std::fs::write(d.join("devnum"), "2\n").unwrap();
    let e = rr3_rk_pick(&RkUsbView { root }).map(|_| ()).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert!(e.msg.contains("bcdUSB"), "{}", e.msg);
}
