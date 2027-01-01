// SPDX-License-Identifier: Apache-2.0
//! 配网连接卡片子命令：`connect --show [--file <path>]`。
//!
//! 读取每机配网热点凭据（缺省 `/etc/rockrobot3/ap-cred`，`--file` 可改），输出热点 SSID/口令、AP 网关地址、面板令牌与 WiFi 二维码载荷，便于
//! 现场贴签/扫码接入。受控展示面（需读凭据权限，通常 sudo），不触总线、不写日志；
//! 读取前拒非普通文件/符号链接，凭据形制非法 fail-closed 点名。

use std::io::Read;
use std::path::{Path, PathBuf};

pub const RR3_AP_CRED_FILE_DEFAULT: &str = "/etc/rockrobot3/ap-cred";
pub const RR3_AP_ADDR_DEFAULT: &str = "10.42.0.1:8080";

const RR3_CONN_USAGE: &str = "connect 支持 --show [--file <path>]";

fn rr3_conn_args(rest: &[String]) -> Result<(PathBuf, String), String> {
    let args: Vec<&str> = rest.iter().map(String::as_str).collect();
    if args.as_slice() == ["--show"] {
        return Ok((
            PathBuf::from(RR3_AP_CRED_FILE_DEFAULT),
            RR3_AP_ADDR_DEFAULT.to_string(),
        ));
    }
    if let ["--show", "--file", p] = args.as_slice() {
        return Ok((PathBuf::from(*p), RR3_AP_ADDR_DEFAULT.to_string()));
    }
    Err(format!("用法: {RR3_CONN_USAGE}"))
}

fn rr3_conn_read(path: &Path) -> Result<String, String> {
    let mut f = super::rr3_open_secret(path)?;
    let mut buf = Vec::new();
    f.by_ref()
        .take(513)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读 {} 失败: {e}", path.display()))?;
    if buf.len() > 512 {
        return Err(format!("{} 过长（配网热点凭据文件）", path.display()));
    }
    String::from_utf8(buf).map_err(|e| format!("{} 非 UTF-8: {e}", path.display()))
}

fn rr3_conn_parse(text: &str) -> Result<(String, String), String> {
    let pairs: Vec<(&str, &str)> = text
        .trim_end()
        .lines()
        .map(|l| l.split_once('='))
        .collect::<Option<_>>()
        .ok_or_else(|| "配网热点凭据文件格式非法".to_string())?;
    let get = |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    };
    let Some((ssid, pass)) = get("ssid").zip(get("pass")) else {
        return Err("配网热点凭据文件缺字段（ssid=/pass=）".to_string());
    };
    let n = pass.chars().count();
    let psk64 = (n == 64) & pass.bytes().all(|b| b.is_ascii_hexdigit());
    let ok_len = (!ssid.is_empty())
        & (ssid.len() <= 32)
        & (!pass.is_empty())
        & (n >= 8)
        & ((n <= 63) | psk64);
    let dirty = [ssid.as_str(), pass.as_str()]
        .iter()
        .any(|v| (v.starts_with('-')) | v.chars().any(char::is_control));
    let unknown = pairs.iter().any(|(k, _)| (*k != "ssid") & (*k != "pass"));
    let dup = pairs
        .iter()
        .enumerate()
        .any(|(i, (k, _))| pairs[..i].iter().any(|(k2, _)| k2 == k));
    if (!ok_len) | dirty | unknown | dup {
        return Err("配网热点凭据形制非法（SSID 1..=32B，口令 8..=63 位或 64 位 hex，无重复键/控制字符/'-' 前缀）".to_string());
    }
    Ok((ssid, pass))
}

fn rr3_qr_esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace(':', "\\:")
        .replace('"', "\\\"")
}

fn rr3_conn_card(ssid: &str, pass: &str, addr: &str, token: &Result<String, String>) -> String {
    let qr = format!("WIFI:T:WPA;S:{};P:{};;", rr3_qr_esc(ssid), rr3_qr_esc(pass));
    let tok = token
        .as_deref()
        .map_or_else(|e| format!("（未读取: {e}）"), str::to_string);
    format!(
        "配网连接卡片（受控展示，勿外传）\n\
         热点 SSID: {ssid}\n\
         热点口令: {pass}\n\
         AP 网关: {addr}\n\
         面板地址: http://{addr}/（默认仅回环监听，AP 访问须按提示启用）\n\
         面板令牌: {tok}\n\
         WiFi 二维码载荷: {qr}\n\
         提示: 经 AP 访问面板须 RR3_PANEL_ADDR=0.0.0.0:8080、[rr3-interact.panel] allow_non_loopback=true、令牌在位；require_tls=true 时须直连 HTTPS 或显式 allow_plaintext_lan=true（仅可信 AP 调试）或反代终止 RR3_PANEL_TLS_TERMINATED=1"
    )
}

/// `rr3-ctl connect --show ...`：解析参数、读受控凭据并渲染连接卡片。
pub fn rr3_conn_run(rest: &[String]) -> Result<String, String> {
    let (path, addr) = rr3_conn_args(rest)?;
    let raw = rr3_conn_read(&path).map_err(|e| format!("{e}（需 sudo 或配网热点凭据未初始化）"))?;
    let (ssid, pass) = rr3_conn_parse(&raw)?;
    let token = super::panel::rr3_panel_token_show();
    Ok(rr3_conn_card(&ssid, &pass, &addr, &token))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rr3-conn-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("ap-cred")
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn card_render_escapes_and_token() {
        let ok = Ok("tok".to_string());
        let card = rr3_conn_card("RR3-1234", "pass;word:8", RR3_AP_ADDR_DEFAULT, &ok);
        assert!(card.contains("热点 SSID: RR3-1234"));
        assert!(card.contains("WIFI:T:WPA;S:RR3-1234;P:pass\\;word\\:8;;"));
        assert!(card.contains("面板令牌: tok"));
        assert!(card.contains("10.42.0.1:8080"));
        assert!(card.contains("RR3_PANEL_ADDR=0.0.0.0:8080"));
        assert!(card.contains("allow_non_loopback=true"));
        let bad = rr3_conn_card(
            "RR3-1234",
            "password",
            RR3_AP_ADDR_DEFAULT,
            &Err("缺".into()),
        );
        assert!(bad.contains("面板令牌: （未读取: 缺）"));
    }

    #[test]
    fn args_shape_checks() {
        let (p, a) = rr3_conn_args(&args(&["--show", "--file", "/tmp/ap-cred"])).unwrap();
        assert_eq!(p, PathBuf::from("/tmp/ap-cred"));
        assert_eq!(a, RR3_AP_ADDR_DEFAULT);
        for bad in [
            args(&["--file", "/tmp/x"]),
            args(&["--show", "--bad"]),
            args(&["--show", "--file"]),
        ] {
            assert!(rr3_conn_args(&bad).unwrap_err().contains("用法"));
        }
    }

    #[test]
    fn show_reads_cred_and_rejects_bad() {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp("show");
        let run = || rr3_conn_run(&args(&["--show", "--file", &p.display().to_string()]));
        std::fs::write(&p, "ssid=RR3-ABCD\npass=password8\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        let out = run().unwrap();
        assert!(out.contains("RR3-ABCD") && out.contains("password8"));
        assert!(out.contains("WIFI:T:WPA;S:RR3-ABCD;P:password8;;"));
        std::fs::write(&p, "ssid=RR3-ABCD\npass=short\n").unwrap();
        assert!(run().unwrap_err().contains("形制非法"));
        std::fs::write(&p, "ssid=RR3-ABCD\nssid=RR3-EFGH\npass=password8\n").unwrap();
        assert!(run().unwrap_err().contains("形制非法"));
        std::fs::write(&p, "ssid=RR3-ABCD\nbadline\n").unwrap();
        assert!(run().unwrap_err().contains("格式非法"));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(run().unwrap_err().contains("权限过宽"));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        let absent = tmp("absent").display().to_string();
        assert!(rr3_conn_run(&args(&["--show", "--file", &absent])).is_err());
    }
}
