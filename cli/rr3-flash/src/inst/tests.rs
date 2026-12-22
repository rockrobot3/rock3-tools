// SPDX-License-Identifier: Apache-2.0
//! host distro 安装适配测试（S42-5）：假安装脚本记录参数，覆盖确认门/目标门/错误透传。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;
use std::os::unix::fs::PermissionsExt;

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
