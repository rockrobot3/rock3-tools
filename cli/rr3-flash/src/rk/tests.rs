// SPDX-License-Identifier: Apache-2.0
//! RK maskrom 适配测试：假 USB sysfs 与假 rkdeveloptool 覆盖 full/erase/多设备拒绝。

use super::*;
use crate::args::rr3_parse;
use crate::cmds::rr3_plan_make;
use crate::tests::{rr3_fixture, rr3_tmp};
use std::os::unix::fs::PermissionsExt;

fn rr3_rk_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_rk_view(dir: &Path, pids: &[&str]) -> RkUsbView {
    let root = dir.join("usb");
    for (i, pid) in pids.iter().enumerate() {
        let d = root.join(format!("1-{}", i + 1));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("idVendor"), "2207\n").unwrap();
        std::fs::write(d.join("idProduct"), format!("{pid}\n")).unwrap();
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

#[test]
fn rk_full_writes_loader_image_reset() {
    let dir = rr3_tmp("rkfull");
    let p = rr3_rk_plan(&dir);
    let view = rr3_rk_view(&dir, &["330c"]);
    let (tool, log) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes", "--json"]);
    let out = rr3_rk_flash_with(&tool, &view, &p, &a).unwrap();
    assert!(out.contains("\"adapter\":\"rkdeveloptool\""));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("db ") && calls.contains("wl 0 ") && calls.contains("reset"));
}

#[test]
fn rk_erase_and_refuse_multi() {
    let dir = rr3_tmp("rkerase");
    let mut p = rr3_rk_plan(&dir);
    p.mode = "erase".into();
    let view = rr3_rk_view(&dir, &["330c", "350a"]);
    let (tool, _) = rr3_rk_tool(&dir);
    let a = rr3_rk_args(&["flash", "--target", "rk3566", "--yes"]);
    assert_eq!(
        rr3_rk_flash_with(&tool, &view, &p, &a).unwrap_err().code,
        RR3_TARGET
    );
    let one = rr3_rk_view(&dir.join("one"), &["350a"]);
    let out = rr3_rk_flash_with(&tool, &one, &p, &a).unwrap();
    assert!(out.contains("action=erase"));
}
