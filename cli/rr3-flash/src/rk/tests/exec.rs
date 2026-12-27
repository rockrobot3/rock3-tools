// SPDX-License-Identifier: Apache-2.0
//! RK 工具执行面用例（S49-475）：输出洪泛封顶拒与失败摘录有界。

use super::super::*;
use crate::tests::rr3_tmp;
use std::os::unix::fs::PermissionsExt;

fn rr3_rk_stub(dir: &Path, name: &str, body: &str) -> String {
    let tool = dir.join(name);
    std::fs::write(&tool, body).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    tool.to_string_lossy().to_string()
}

/// 工具输出洪泛须封顶拒并点名（旧实现 output() 无界整收且成功退出即放行）。
#[test]
fn rk_output_cap_rejected() {
    let dir = rr3_tmp("rkcap");
    let body = "#!/bin/sh\ni=0\nwhile [ $i -lt 300 ]; do printf '%01024d' 0 >&2; i=$((i + 1)); done\nexit 0\n";
    let t = rr3_rk_stub(&dir, "rkflood", body);
    let e = rr3_rk_run(&t, &["db".into()]).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert!(e.msg.contains("输出超长"), "{}", e.msg);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 失败回执的 stderr 摘录须有界并标截断，不得把整段工具输出塞进错误行。
#[test]
fn rk_stderr_excerpt_bounded() {
    let dir = rr3_tmp("rkexcerpt");
    let body = "#!/bin/sh\ni=0\nwhile [ $i -lt 40 ]; do printf '%0100d' 0 >&2; i=$((i + 1)); done\nexit 1\n";
    let t = rr3_rk_stub(&dir, "rkerr", body);
    let e = rr3_rk_run(&t, &["wl".into()]).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("截断"), "{}", e.msg);
    assert!(e.msg.len() < 2400, "错误行须有界: {}", e.msg.len());
    let _ = std::fs::remove_dir_all(&dir);
}
