// SPDX-License-Identifier: Apache-2.0
//! 外部工具路径环境裁决（S49-222）：`RR3_RKDEV`/`RR3_ESPTOOL`/`RR3_SSH`/
//! `RR3_INSTALL_SH` 统一收口；空/空白或非 UTF-8 点名拒，不静默回落缺省工具。

use std::ffi::OsString;

use crate::err::{rr3_err, Rr3Err, RR3_USAGE};

/// 工具路径裁决（单一读点）：未设 → 缺省工具；已设但空/空白或非 UTF-8 →
/// 点名拒（旧 `.unwrap_or_else` 把坏值静默折成缺省工具，可能调错工具写盘）。
pub(crate) fn rr3_tool_env(name: &str, raw: Option<OsString>, def: &str) -> Result<String, Rr3Err> {
    let Some(os) = raw else {
        return Ok(def.to_string());
    };
    let Some(s) = os.to_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(rr3_err(
            RR3_USAGE,
            format!("环境变量 {name} 已设置但为空或非 UTF-8（拒绝回落缺省工具 {def}）"),
            format!("设为有效工具命令/路径，或取消设置 {name} 使用缺省 {def}"),
        ));
    };
    Ok(s.to_string())
}

/// 工具路径裁决（按变量名自查）：与 [`rr3_tool_env`] 同纪律；变量名只写一次，
/// 杜绝「点名变量」与「读值变量」写岔。
pub(crate) fn rr3_tool_of(name: &str, def: &str) -> Result<String, Rr3Err> {
    rr3_tool_env(name, std::env::var_os(name), def)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn tool_env_pick_and_reject() {
        assert_eq!(rr3_tool_env("RR3_SSH", None, "ssh").unwrap(), "ssh");
        assert_eq!(
            rr3_tool_env("RR3_SSH", Some(OsString::from(" /bin/ssh ")), "ssh").unwrap(),
            "/bin/ssh"
        );
        for raw in [OsString::from("  "), OsString::from_vec(vec![0xff, 0xfe])] {
            let e = rr3_tool_env("RR3_ESPTOOL", Some(raw), "esptool").unwrap_err();
            assert_eq!(e.code, RR3_USAGE);
            assert!(e.msg.contains("RR3_ESPTOOL") && e.msg.contains("非 UTF-8"));
        }
    }
}
