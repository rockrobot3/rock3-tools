// SPDX-License-Identifier: Apache-2.0
//! 配网连接卡片子命令：`connect --show [--file <path>] [--addr <ip:port>]`。
//!
//! 读取每机配网热点凭据（缺省 `/etc/rockrobot3/ap-cred`，env `RR3_AP_CRED_FILE`
//! 可改），输出热点 SSID/口令、AP 网关地址、面板令牌与 WiFi 二维码载荷，便于
//! 现场贴签/扫码接入。受控展示面（需读凭据权限，通常 sudo），不触总线、不写日志；
//! 读取前拒非普通文件/符号链接，凭据形制非法 fail-closed 点名。

use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

pub const RR3_AP_CRED_FILE_ENV: &str = "RR3_AP_CRED_FILE";
pub const RR3_AP_CRED_FILE_DEFAULT: &str = "/etc/rockrobot3/ap-cred";
pub const RR3_AP_ADDR_DEFAULT: &str = "10.42.0.1:8080";

fn rr3_conn_usage() -> String {
    "connect 支持 --show [--file <path>] [--addr <ip:port>]".to_string()
}

fn rr3_conn_args(rest: &[String]) -> Result<(PathBuf, String), String> {
    let mut show = false;
    let mut file: Option<String> = None;
    let mut addr = RR3_AP_ADDR_DEFAULT.to_string();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--show" => {
                if show {
                    return Err("--show 重复".to_string());
                }
                show = true;
                i += 1;
            }
            "--file" => {
                let v = rr3_conn_val(rest, i, "--file")?;
                if file.replace(v).is_some() {
                    return Err("--file 重复".to_string());
                }
                i += 2;
            }
            "--addr" => {
                let v = rr3_conn_val(rest, i, "--addr")?;
                v.parse::<SocketAddr>()
                    .map_err(|e| format!("--addr 须 ip:port（收到 {v}）: {e}"))?;
                addr = v;
                i += 2;
            }
            other => return Err(format!("未知参数 {other}（{}）", rr3_conn_usage())),
        }
    }
    if !show {
        return Err(format!("connect 缺动作 --show（{}）", rr3_conn_usage()));
    }
    let path = match file {
        Some(f) => PathBuf::from(f),
        None => super::rr3_file_env(
            RR3_AP_CRED_FILE_ENV,
            RR3_AP_CRED_FILE_DEFAULT,
            std::env::var_os(RR3_AP_CRED_FILE_ENV),
        )?,
    };
    Ok((path, addr))
}

fn rr3_conn_val(rest: &[String], i: usize, flag: &str) -> Result<String, String> {
    let Some(v) = rest.get(i + 1) else {
        return Err(format!("{flag} 缺值"));
    };
    if v.trim().is_empty() || v.starts_with('-') {
        return Err(format!("{flag} 缺值（收到疑似开关或空值 {v:?}）"));
    }
    Ok(v.clone())
}

fn rr3_conn_read(path: &Path) -> Result<String, String> {
    let mut f = super::rr3_open_regular(path)?;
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
    let mut ssid: Option<String> = None;
    let mut pass: Option<String> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        rr3_conn_line(line, &mut ssid, &mut pass)?;
    }
    let (ssid, pass) = rr3_conn_pair(ssid, pass)?;
    rr3_conn_check(&ssid, &pass)?;
    Ok((ssid, pass))
}

fn rr3_conn_line(
    line: &str,
    ssid: &mut Option<String>,
    pass: &mut Option<String>,
) -> Result<(), String> {
    if let Some(v) = line.strip_prefix("ssid=") {
        return rr3_conn_put(ssid, v, "ssid");
    }
    if let Some(v) = line.strip_prefix("pass=") {
        return rr3_conn_put(pass, v, "pass");
    }
    Err("配网热点凭据文件格式非法".to_string())
}

fn rr3_conn_put(slot: &mut Option<String>, v: &str, name: &str) -> Result<(), String> {
    if slot.replace(v.to_string()).is_some() {
        return Err(format!("配网热点凭据文件重复 {name}"));
    }
    Ok(())
}

fn rr3_conn_pair(ssid: Option<String>, pass: Option<String>) -> Result<(String, String), String> {
    match (ssid, pass) {
        (Some(s), Some(p)) => Ok((s, p)),
        _ => Err("配网热点凭据文件缺字段（ssid=/pass=）".to_string()),
    }
}

fn rr3_conn_check(ssid: &str, pass: &str) -> Result<(), String> {
    let n = pass.chars().count();
    let psk64 = n == 64 && pass.bytes().all(|b| b.is_ascii_hexdigit());
    let ok_len =
        !ssid.is_empty() && ssid.len() <= 32 && !pass.is_empty() && (n <= 63 || psk64) && n >= 8;
    if !ok_len {
        return Err("配网热点凭据形制非法（SSID 1..=32B，口令 8..=63 位或 64 位 hex）".to_string());
    }
    let dirty = [ssid, pass]
        .iter()
        .any(|v| v.starts_with('-') || v.chars().any(char::is_control));
    if dirty {
        return Err("配网热点凭据含控制字符或 '-' 前缀（拒展示）".to_string());
    }
    Ok(())
}

fn rr3_qr_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(c);
    }
    out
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
         面板地址: http://{addr}/\n\
         面板令牌: {tok}\n\
         WiFi 二维码载荷: {qr}\n\
         提示: 经 AP 访问面板须 [rr3-interact.panel] allow_non_loopback=true 且令牌在位（默认仅本机回环）"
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

    #[test]
    fn card_render_escapes_and_token() {
        let card = rr3_conn_card(
            "RR3-1234",
            "pass;word:8",
            RR3_AP_ADDR_DEFAULT,
            &Ok("tok".to_string()),
        );
        assert!(card.contains("热点 SSID: RR3-1234"));
        assert!(card.contains("WiFi 二维码载荷: WIFI:T:WPA;S:RR3-1234;P:pass\\;word\\:8;;"));
        assert!(card.contains("面板令牌: tok"));
        assert!(card.contains("10.42.0.1:8080"));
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
        let args = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (p, a) = rr3_conn_args(&args(&[
            "--show",
            "--file",
            "/tmp/ap-cred",
            "--addr",
            "10.42.0.1:9000",
        ]))
        .unwrap();
        assert_eq!(p, PathBuf::from("/tmp/ap-cred"));
        assert_eq!(a, "10.42.0.1:9000");
        assert!(rr3_conn_args(&args(&["--file", "/tmp/x"]))
            .unwrap_err()
            .contains("缺动作 --show"));
        assert!(rr3_conn_args(&args(&["--show", "--bad"]))
            .unwrap_err()
            .contains("未知参数 --bad"));
        assert!(rr3_conn_args(&args(&["--show", "--file"]))
            .unwrap_err()
            .contains("缺值"));
        assert!(rr3_conn_args(&args(&["--show", "--addr", "not-ip"]))
            .unwrap_err()
            .contains("--addr 须 ip:port"));
        assert!(rr3_conn_args(&args(&["--show", "--show"]))
            .unwrap_err()
            .contains("重复"));
    }

    #[test]
    fn show_reads_cred_and_rejects_bad() {
        let p = tmp("show");
        std::fs::write(&p, "ssid=RR3-ABCD\npass=password8\n").unwrap();
        let out = rr3_conn_run(&[
            "--show".into(),
            "--file".into(),
            p.display().to_string(),
            "--addr".into(),
            "10.42.0.1:8080".into(),
        ])
        .unwrap();
        assert!(out.contains("RR3-ABCD") && out.contains("password8"));
        assert!(out.contains("WIFI:T:WPA;S:RR3-ABCD;P:password8;;"));
        std::fs::write(&p, "ssid=RR3-ABCD\npass=short\n").unwrap();
        assert!(
            rr3_conn_run(&["--show".into(), "--file".into(), p.display().to_string()])
                .unwrap_err()
                .contains("形制非法")
        );
        std::fs::write(&p, "ssid=RR3-ABCD\nextra=1\n").unwrap();
        assert!(
            rr3_conn_run(&["--show".into(), "--file".into(), p.display().to_string()])
                .unwrap_err()
                .contains("格式非法")
        );
        std::fs::write(&p, "ssid=RR3-ABCD\nssid=RR3-EFGH\npass=password8\n").unwrap();
        assert!(
            rr3_conn_run(&["--show".into(), "--file".into(), p.display().to_string()])
                .unwrap_err()
                .contains("重复 ssid")
        );
        assert!(rr3_conn_run(&[
            "--show".into(),
            "--file".into(),
            tmp("absent").display().to_string()
        ])
        .is_err());
    }
}
