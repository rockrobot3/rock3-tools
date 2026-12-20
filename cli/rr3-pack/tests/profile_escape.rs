// SPDX-License-Identifier: Apache-2.0
//! `rr3-pack --print-slots` 读口与打包同口径拒逃逸 `--profile`
//! （`rock3-profiles/../...` 不得读仓外文件；真起二进制验用法退出码）。

use std::process::Command;

#[test]
fn print_slots_rejects_escape() {
    let out = Command::new(env!("CARGO_BIN_EXE_rr3-pack"))
        .args([
            "--print-slots",
            "--repo",
            ".",
            "--profile",
            "rock3-profiles/../VERSION",
        ])
        .output()
        .expect("rr3-pack 可执行");
    assert!(!out.status.success(), "逃逸 profile 须拒");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("逃逸"), "{err}");
}
