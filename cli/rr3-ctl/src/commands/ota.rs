// SPDX-License-Identifier: Apache-2.0
//! `ota` 子命令参数面：把在线升级 CLI 参数转成 `rr3.ctl.ota` 的 JSON params。
//!
//! 参数形制（未知参数/重复参数/缺值/非无符号 limit）在本层当场拒，不发总线；
//! 语义校验（必填项、confirm 确认门、slot 越权、pub/slot-dev 二选一、降级成对）
//! 由 rrd 执行面单点负责（与 `rr3-ota-ctl` 同一口径），CLI 不另抄一份真值。

use serde_json::{json, Map, Value};

use super::run_with_params;

/// 需带值的参数（flag 去掉 `--` 并把 `-` 换 `_` 即 params 键名）。
const RR3_OTA_VALUE_FLAGS: [&str; 15] = [
    "--url",
    "--platform",
    "--board",
    "--version",
    "--current-version",
    "--pub",
    "--pub-dir",
    "--slot",
    "--slot-dev",
    "--dev-dir",
    "--bootconf",
    "--env",
    "--cmdline",
    "--altcmd",
    "--limit",
];

/// 布尔开关（出现即 true）。
const RR3_OTA_BOOL_FLAGS: [&str; 2] = ["--allow-downgrade", "--confirm"];

/// 空参拒因（列出可用参数面与确认门）。
const RR3_OTA_USAGE: &str =
    "ota 需要在线升级参数（--url/--platform/--board/--version/--pub|--pub-dir/\
--slot/--slot-dev|--dev-dir/--bootconf/--env/--cmdline/--altcmd/--limit 且 --confirm）";

/// flag → params 键名（`--slot-dev` → `slot_dev`）。
fn rr3_ota_key(flag: &str) -> String {
    flag.trim_start_matches("--").replace('-', "_")
}

/// 参数值归一：`--limit` 转 u32（非无符号整数即拒），其余原样字符串。
fn rr3_ota_val(flag: &str, raw: &str) -> Result<Value, String> {
    if flag != "--limit" {
        return Ok(json!(raw));
    }
    raw.parse::<u32>()
        .map(|n| json!(n))
        .map_err(|_| format!("ota 参数 --limit 只收无符号整数（收到 {raw:?}）"))
}

/// 写 params 键：重复参数当场拒。
fn rr3_ota_put(obj: &mut Map<String, Value>, flag: &str, val: Value) -> Result<(), String> {
    obj.insert(rr3_ota_key(flag), val)
        .is_none()
        .then_some(())
        .ok_or_else(|| format!("ota 重复参数 {flag}"))
}

/// 是否是 ota 已知参数（值参数或布尔开关）：用于缺值判定。
fn rr3_ota_flag(raw: &str) -> bool {
    RR3_OTA_VALUE_FLAGS
        .iter()
        .chain(RR3_OTA_BOOL_FLAGS.iter())
        .any(|f| *f == raw)
}

/// 解析单步参数：返回 (flag, 值, 前进格数)。
fn rr3_ota_parse_one(args: &[String], i: usize) -> Result<(String, Value, usize), String> {
    let flag = args[i].as_str();
    if RR3_OTA_BOOL_FLAGS.contains(&flag) {
        return Ok((flag.to_string(), Value::Bool(true), 1));
    }
    if !RR3_OTA_VALUE_FLAGS.contains(&flag) {
        return Err(format!(
            "ota 未知参数 {flag}（可用：{} {}）",
            RR3_OTA_VALUE_FLAGS.join(" "),
            RR3_OTA_BOOL_FLAGS.join(" ")
        ));
    }
    let Some(raw) = args
        .get(i + 1)
        .filter(|raw| !raw.is_empty() & !raw.starts_with("--"))
    else {
        let saw = args
            .get(i + 1)
            .filter(|r| rr3_ota_flag(r.as_str()))
            .map(|s| format!("（后跟开关 {s}）"))
            .unwrap_or_default();
        return Err(format!("ota 参数 {flag} 缺参数值{saw}"));
    };
    Ok((flag.to_string(), rr3_ota_val(flag, raw)?, 2))
}

/// 解析 `ota` 余参为 params 对象（空参直接拒，不猜默认值）。
pub(crate) fn rr3_ota_params(args: &[String]) -> Result<Value, String> {
    if args.is_empty() {
        return Err(RR3_OTA_USAGE.to_string());
    }
    let mut obj = Map::new();
    let mut i = 0;
    while i < args.len() {
        let (flag, val, step) = rr3_ota_parse_one(args, i)?;
        rr3_ota_put(&mut obj, &flag, val)?;
        i += step;
    }
    Ok(Value::Object(obj))
}

/// `ota` 子命令：解析参数 → 发 `rr3.ctl.ota` → 渲染回执/拒因。
pub fn rr3_ota_run(bus: &str, args: &[String]) -> Result<String, String> {
    let params = rr3_ota_params(args)?;
    run_with_params("ota", bus, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_args_rejected() {
        let e = rr3_ota_params(&[]).unwrap_err();
        assert!(e.contains("--confirm"), "缺参文案点确认门: {e}");
    }

    #[test]
    fn full_params_assembled() {
        let p = rr3_ota_params(&v(&[
            "--url",
            "https://example.test/ota",
            "--platform",
            "rk3566",
            "--board",
            "radxa-zero3",
            "--version",
            "0.0.9",
            "--current-version",
            "0.0.8",
            "--allow-downgrade",
            "--pub-dir",
            "/keys",
            "--slot",
            "rr_b",
            "--dev-dir",
            "/dev/disk/by-label",
            "--bootconf",
            "/boot/extlinux.conf",
            "--env",
            "/etc/fw_env.config",
            "--cmdline",
            "/proc/cmdline",
            "--altcmd",
            "run altbootcmd",
            "--limit",
            "3",
            "--confirm",
        ]))
        .unwrap();
        assert_eq!(p["url"], "https://example.test/ota");
        assert_eq!(p["current_version"], "0.0.8");
        assert_eq!(p["allow_downgrade"], true);
        assert_eq!(p["pub_dir"], "/keys");
        assert_eq!(p["dev_dir"], "/dev/disk/by-label");
        assert_eq!(p["limit"], 3);
        assert_eq!(p["confirm"], true);
    }

    #[test]
    fn shape_errors_rejected() {
        let e = rr3_ota_params(&v(&["--bogus"])).unwrap_err();
        assert!(e.contains("未知参数"), "{e}");
        let e = rr3_ota_params(&v(&["--url"])).unwrap_err();
        assert!(e.contains("缺参数值"), "{e}");
        let e = rr3_ota_params(&v(&["--limit", "x"])).unwrap_err();
        assert!(e.contains("无符号整数"), "{e}");
        let e = rr3_ota_params(&v(&["--slot", "rr_a", "--slot", "rr_b"])).unwrap_err();
        assert!(e.contains("重复参数"), "{e}");
    }

    #[test]
    fn missing_value_before_flag_rejected() {
        let e = rr3_ota_params(&v(&["--confirm", "--altcmd", "--limit", "3"])).unwrap_err();
        assert!(e.contains("--altcmd") && e.contains("缺参数值"), "{e}");
        let e = rr3_ota_params(&v(&["--url", "--confirm"])).unwrap_err();
        assert!(e.contains("--url") && e.contains("缺参数值"), "{e}");
        let e = rr3_ota_params(&v(&["--url", "--bogus", "--confirm"])).unwrap_err();
        assert!(
            e.contains("--url") && e.contains("缺参数值"),
            "拼错的长开关不得被吞成参数值: {e}"
        );
        let e = rr3_ota_params(&v(&["--url", "", "--confirm"])).unwrap_err();
        assert!(e.contains("--url") && e.contains("缺参数值"), "{e}");
    }
}
