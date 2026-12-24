// SPDX-License-Identifier: Apache-2.0
//! ESP32 烧录适配测试（S43-1/2）：假 esptool 记录参数，覆盖模式与确认门。

use std::path::Path;

use super::*;
use crate::args::rr3_parse;
use crate::cmds::rr3_plan_make;
use crate::err::RR3_USAGE;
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
