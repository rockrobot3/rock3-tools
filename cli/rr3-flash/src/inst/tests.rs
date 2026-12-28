// SPDX-License-Identifier: Apache-2.0
//! host distro 安装适配测试（S42-5）：假安装脚本记录参数，覆盖确认门/目标门/错误透传。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;
use std::os::unix::fs::PermissionsExt;

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_fake(dir: &Path, body: &str) -> String {
    let p = dir.join("fake-install.sh");
    std::fs::write(&p, format!("#!/usr/bin/env bash\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().to_string()
}

#[test]
fn inst_distro_guards_and_wrapper() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("inst");
    let bundle = dir.join("bundle.tar.gz");
    std::fs::write(&bundle, b"fake").unwrap();
    let log = dir.join("args.log");
    let sh = rr3_fake(
        &dir,
        &format!(
            "printf '%s\\n' \"$*\" > '{}'\necho PASS  fake-install",
            log.display()
        ),
    );
    std::env::set_var("RR3_INSTALL_SH", &sh);

    let a = rr3_args(&[
        "install-distro",
        "--target",
        "host-distro",
        "--bundle",
        bundle.to_str().unwrap(),
        "--check-only",
        "--json",
    ]);
    let out = rr3_cmd_install(&a).unwrap();
    assert!(out.contains("\"command\":\"install-distro\""));
    assert!(out.contains("\"check_only\":true"));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("--check-only"));

    let a2 = rr3_args(&[
        "install-distro",
        "--target",
        "host-distro",
        "--bundle",
        bundle.to_str().unwrap(),
    ]);
    assert_eq!(rr3_cmd_install(&a2).unwrap_err().code, RR3_USAGE);

    let a3 = rr3_args(&[
        "install-distro",
        "--target",
        "pi4b",
        "--bundle",
        bundle.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(rr3_cmd_install(&a3).unwrap_err().code, RR3_TARGET);

    let a4 = rr3_args(&[
        "install-distro",
        "--target",
        "host-distro",
        "--bundle",
        dir.join("missing.tar.gz").to_str().unwrap(),
        "--check-only",
    ]);
    assert_eq!(rr3_cmd_install(&a4).unwrap_err().code, RR3_INTEGRITY);

    let bad = rr3_fake(&dir, "echo 'FAIL  fake broken' >&2\nexit 1");
    std::env::set_var("RR3_INSTALL_SH", &bad);
    let a5 = rr3_args(&[
        "install-distro",
        "--target",
        "host-distro",
        "--bundle",
        bundle.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(rr3_cmd_install(&a5).unwrap_err().code, RR3_FLASH);
}

/// R3-a3：host-distro 生命周期统一——`flash` 与 `install-distro` 走同一函数/同一脚本参数。
#[test]
fn host_flash_install_same_path() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("instflash");
    let bundle = dir.join("bundle.tar.gz");
    std::fs::write(&bundle, b"fake").unwrap();
    let log = dir.join("args.log");
    let sh = rr3_fake(
        &dir,
        &format!(
            "printf '%s\\n' \"$*\" > '{}'\necho PASS  fake-install",
            log.display()
        ),
    );
    std::env::set_var("RR3_INSTALL_SH", &sh);
    let a = rr3_args(&[
        "flash",
        "--target",
        "host-distro",
        "--bundle",
        bundle.to_str().unwrap(),
        "--check-only",
        "--json",
    ]);
    let out = crate::cmds::rr3_cmd_flash(&a).unwrap();
    assert!(out.contains("\"command\":\"flash\""), "{out}");
    assert!(out.contains("\"installer\""), "{out}");
    let flash_calls = std::fs::read_to_string(&log).unwrap();
    let b = rr3_args(&[
        "install-distro",
        "--target",
        "host-distro",
        "--bundle",
        bundle.to_str().unwrap(),
        "--check-only",
        "--json",
    ]);
    let out2 = crate::inst::rr3_cmd_install(&b).unwrap();
    assert!(out2.contains("\"command\":\"install-distro\""), "{out2}");
    let inst_calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(flash_calls, inst_calls, "双入口脚本参数须一致");
    assert!(flash_calls.contains("--check-only"));
    let c = rr3_args(&["flash", "--target", "host-distro", "--json"]);
    assert_eq!(crate::cmds::rr3_cmd_flash(&c).unwrap_err().code, RR3_USAGE);
}
