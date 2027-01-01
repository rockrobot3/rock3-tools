// SPDX-License-Identifier: Apache-2.0
//! BLE 配对码受控展示子命令：`ble pin --path|--show|--rotate [--file <path>]`。
//!
//! 配对码文件缺省 `/etc/rockrobot3/ble-pin`（0600，env `RR3_BLE_PIN_FILE` 可改）；
//! `--show` 显式打印（需读权限，通常 sudo），`--rotate` 原子换写 6 位随机数字并置
//! 0600 不打印新值，重启 rrd 重开 BLE 会话生效。不触总线、不进日志；读取前拒
//! 非普通文件/符号链接，形制非法 fail-closed 点名。

use std::io::Read;
use std::path::{Path, PathBuf};

pub const RR3_BLE_PIN_FILE_ENV: &str = "RR3_BLE_PIN_FILE";
pub const RR3_BLE_PIN_FILE_DEFAULT: &str = "/etc/rockrobot3/ble-pin";

fn rr3_ble_path(rest: &[String]) -> Result<PathBuf, String> {
    let hint = "ble pin 支持 --path|--show|--rotate [--file <path>]";
    match super::rr3_file_flag(rest, hint)? {
        Some(f) => Ok(PathBuf::from(f)),
        None => super::rr3_file_env(
            RR3_BLE_PIN_FILE_ENV,
            RR3_BLE_PIN_FILE_DEFAULT,
            std::env::var_os(RR3_BLE_PIN_FILE_ENV),
        ),
    }
}

fn rr3_ble_pin_shape(pin: &str) -> Result<(), String> {
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err("BLE 配对码形制非法（须 6 位数字）".to_string());
    }
    Ok(())
}

fn rr3_ble_read(path: &Path) -> Result<String, String> {
    let mut f = super::rr3_open_secret(path)?;
    let mut buf = Vec::new();
    f.by_ref()
        .take(17)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读 {} 失败: {e}", path.display()))?;
    if buf.len() > 16 {
        return Err(format!(
            "{} 过长（BLE 配对码文件应为 6 位数字）",
            path.display()
        ));
    }
    String::from_utf8(buf).map_err(|e| format!("{} 非 UTF-8: {e}", path.display()))
}

fn rr3_ble_show(path: &Path) -> Result<String, String> {
    let raw = rr3_ble_read(path).map_err(|e| format!("{e}（需 sudo 或 BLE 配对码未初始化）"))?;
    let pin = raw.trim();
    if pin.is_empty() {
        return Err(format!("{} 为空", path.display()));
    }
    rr3_ble_pin_shape(pin)?;
    Ok(pin.to_string())
}

fn rr3_ble_rotate(path: &Path) -> Result<String, String> {
    let pin = rr_ipc::rr3_rand_digits(6)?;
    rr3_ble_pin_shape(&pin)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("建目录 {} 失败: {e}", parent.display()))?;
    }
    let tmp = rr_ipc::persist::rr3_tmp_of(path, "tmp");
    let body = format!("{pin}\n");
    rr_ipc::persist::rr3_store_perm(path, &tmp, body.as_bytes(), 0o600)?;
    Ok(format!(
        "已轮换 BLE 配对码: {}（0600，6 位；重启 rrd 生效）",
        path.display()
    ))
}

/// `rr3-ctl ble pin <action>`：表驱动解析动作与文件路径后执行。
pub fn rr3_ble_run(rest: &[String]) -> Result<String, String> {
    let Some(sub) = rest.first().map(String::as_str) else {
        return Err("用法: rr3-ctl ble pin --path|--show|--rotate [--file <path>]".to_string());
    };
    if sub != "pin" {
        return Err(format!("未知 ble 子命令 {sub}（可用 pin）"));
    }
    let flags = &rest[1..];
    let Some(act) = flags.first().map(String::as_str) else {
        return Err("缺动作：--path|--show|--rotate".to_string());
    };
    let path = rr3_ble_path(&flags[1..])?;
    match act {
        "--path" => Ok(path.display().to_string()),
        "--show" => rr3_ble_show(&path),
        "--rotate" => rr3_ble_rotate(&path),
        other => Err(format!("未知动作 {other}（可用 --path|--show|--rotate）")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rr3-ble-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("ble-pin")
    }

    #[test]
    fn ble_pin_path_show_rotate() {
        let p = tmp("ops");
        let s = p.display().to_string();
        let args = |a: &str| {
            vec![
                "pin".to_string(),
                a.to_string(),
                "--file".to_string(),
                s.clone(),
            ]
        };
        assert_eq!(rr3_ble_run(&args("--path")).unwrap(), s);
        assert!(rr3_ble_run(&args("--show")).is_err(), "未初始化须报错");
        rr3_ble_run(&args("--rotate")).unwrap();
        let pin = rr3_ble_run(&args("--show")).unwrap();
        assert_eq!(pin.len(), 6);
        assert!(pin.bytes().all(|b| b.is_ascii_digit()), "配对码须 6 位数字");
        let meta = std::fs::metadata(&p).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert!(!p.with_extension("tmp").exists(), "原子换写后不得残留 tmp");
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            format!("{pin}\n"),
            "文件内容与 --show 一致"
        );
        let bad_sub = vec!["bad".to_string()];
        assert!(rr3_ble_run(&bad_sub)
            .unwrap_err()
            .contains("未知 ble 子命令 bad"));
        let bad_act = vec!["pin".to_string(), "--bad".to_string()];
        assert!(rr3_ble_run(&bad_act)
            .unwrap_err()
            .contains("未知动作 --bad"));
        let no_act = vec!["pin".to_string()];
        assert!(rr3_ble_run(&no_act).unwrap_err().contains("缺动作"));
        assert!(rr3_ble_run(&[]).unwrap_err().contains("用法"));
        let typo = vec![
            "pin".to_string(),
            "--rotate".to_string(),
            "--files".to_string(),
            s.clone(),
        ];
        assert!(
            rr3_ble_run(&typo).unwrap_err().contains("未知参数 --files"),
            "拼错开关不得静默落到缺省配对码文件去轮换"
        );
    }

    fn write_secret(p: &std::path::Path, s: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(p, s).unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[test]
    fn ble_pin_bad_content_rejected() {
        let p = tmp("bad");
        write_secret(&p, "12ab\n");
        let args = vec![
            "pin".to_string(),
            "--show".to_string(),
            "--file".to_string(),
            p.display().to_string(),
        ];
        assert!(rr3_ble_run(&args).unwrap_err().contains("形制非法"));
        write_secret(&p, "123456789\n");
        assert!(rr3_ble_run(&args).unwrap_err().contains("形制非法"));
        let q = tmp("loose");
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&q, "123456\n").unwrap();
        std::fs::set_permissions(&q, std::fs::Permissions::from_mode(0o644)).unwrap();
        let loose = vec![
            "pin".to_string(),
            "--show".to_string(),
            "--file".to_string(),
            q.display().to_string(),
        ];
        assert!(rr3_ble_run(&loose).unwrap_err().contains("权限过宽"));
    }

    #[test]
    fn ble_env_unset_and_bad() {
        let args = vec!["pin".to_string(), "--path".to_string()];
        if std::env::var_os(RR3_BLE_PIN_FILE_ENV).is_none() {
            assert_eq!(
                rr3_ble_run(&args).unwrap(),
                RR3_BLE_PIN_FILE_DEFAULT.to_string()
            );
        }
        let bad = std::ffi::OsString::from("   ");
        let e =
            super::super::rr3_file_env(RR3_BLE_PIN_FILE_ENV, RR3_BLE_PIN_FILE_DEFAULT, Some(bad))
                .unwrap_err();
        assert!(
            e.contains(RR3_BLE_PIN_FILE_ENV) && e.contains("拒绝回落"),
            "{e}"
        );
    }
}
