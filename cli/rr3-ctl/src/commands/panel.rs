// SPDX-License-Identifier: Apache-2.0
//! 面板令牌运维子命令（S35）：`panel token --path|--show|--rotate [--file <p>]`。
//!
//! 令牌文件缺省 `/etc/rockrobot3/panel-token`（env `RR3_PANEL_TOKEN_FILE` 可改）；
//! `--show` 显式打印（需读权限，通常 sudo）；`--rotate` 原子替换为 32 字节随机 hex
//! 并置 0600，不打印新值，重启 rrd 生效。不触总线。

use std::io::Read;
use std::path::{Path, PathBuf};

pub const RR3_PANEL_TOKEN_FILE_ENV: &str = "RR3_PANEL_TOKEN_FILE";
pub const RR3_PANEL_TOKEN_ENV: &str = "RR3_PANEL_TOKEN";
pub const RR3_PANEL_TOKEN_FILE_DEFAULT: &str = "/etc/rockrobot3/panel-token";

fn rr3_panel_path(rest: &[String]) -> Result<PathBuf, String> {
    let mut file: Option<String> = None;
    let mut i = 0;
    while i < rest.len() {
        let a = rest[i].as_str();
        if a == "--file" {
            let Some(v) = rest.get(i + 1) else {
                return Err("--file 缺路径".to_string());
            };
            if v.trim().is_empty() | v.starts_with('-') {
                return Err(format!("--file 缺路径（收到疑似开关或空值 {v:?}）"));
            }
            if file.is_some() {
                return Err("--file 重复".to_string());
            }
            file = Some(v.clone());
            i += 2;
        } else {
            return Err(format!(
                "未知参数 {a}（panel token 支持 --path|--show|--rotate [--file <path>]）"
            ));
        }
    }
    let Some(f) = file else {
        return rr3_panel_env(std::env::var_os(RR3_PANEL_TOKEN_FILE_ENV));
    };
    Ok(PathBuf::from(f))
}

/// 环境变量令牌路径：未设走缺省；已设但为空/非 UTF-8 点名拒（不回落缺省去轮换错文件）。
fn rr3_panel_env(raw: Option<std::ffi::OsString>) -> Result<PathBuf, String> {
    let Some(os) = raw else {
        return Ok(PathBuf::from(RR3_PANEL_TOKEN_FILE_DEFAULT));
    };
    let Some(s) = os.to_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(format!(
            "环境变量 {RR3_PANEL_TOKEN_FILE_ENV} 已设置但为空或非 UTF-8（拒绝回落缺省令牌路径）"
        ));
    };
    Ok(PathBuf::from(s))
}

fn rr3_panel_hex(n: usize) -> Result<String, String> {
    let mut buf = vec![0u8; n];
    let mut f =
        std::fs::File::open("/dev/urandom").map_err(|e| format!("打开 /dev/urandom 失败: {e}"))?;
    f.read_exact(&mut buf)
        .map_err(|e| format!("读取 /dev/urandom 失败: {e}"))?;
    let mut out = String::with_capacity(n * 2);
    for b in buf {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

fn rr3_panel_read(path: &Path) -> Result<String, String> {
    let mut f = super::rr3_open_regular(path)?;
    let mut buf = Vec::new();
    f.by_ref()
        .take(129)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() > 128 {
        return Err("令牌文件过长".to_string());
    }
    String::from_utf8(buf).map_err(|e| e.to_string())
}

fn rr3_panel_write(path: &Path, token: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("建目录 {} 失败: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("tmp");
    rr_ipc::persist::rr3_store_perm(path, &tmp, token.as_bytes(), 0o600)
}

type PanelAct = fn(&Path) -> Result<String, String>;

/// `rr3-ctl panel token <action>`：表驱动解析动作与文件路径后执行。
pub fn rr3_panel_run(rest: &[String]) -> Result<String, String> {
    let Some(sub) = rest.first().map(String::as_str) else {
        return Err("用法: rr3-ctl panel token --path|--show|--rotate [--file <path>]".to_string());
    };
    let Some(("token", tail)) = rest.split_first().map(|(a, b)| (a.as_str(), b)) else {
        return Err(format!("未知 panel 子命令 {sub}（可用 token）"));
    };
    let Some((act, flags)) = tail.split_first() else {
        return Err("缺动作：--path|--show|--rotate".to_string());
    };
    let table: [(&str, PanelAct); 3] = [
        ("--path", rr3_panel_act_path),
        ("--show", rr3_panel_show),
        ("--rotate", rr3_panel_rotate),
    ];
    let Some((_, run)) = table.iter().find(|(n, _)| *n == act.as_str()) else {
        return Err(format!("未知动作 {act}（可用 --path|--show|--rotate）"));
    };
    run(&rr3_panel_path(flags)?)
}

fn rr3_panel_act_path(path: &Path) -> Result<String, String> {
    Ok(path.display().to_string())
}

/// 面板令牌 env 裁决（单一读点）：未设/空白 → `Ok(None)`；非 UTF-8 → 点名 `Err`
/// （不静默当未设：坏值当缺席会转去读文件并误报「需 sudo 或面板未初始化」）。
fn rr3_panel_tok_of(raw: Option<std::ffi::OsString>) -> Result<Option<String>, String> {
    let Some(os) = raw else {
        return Ok(None);
    };
    let Some(s) = os.to_str() else {
        return Err(format!(
            "环境变量 {RR3_PANEL_TOKEN_ENV} 已设置但非 UTF-8（拒绝当未设）"
        ));
    };
    let v = s.trim();
    if v.is_empty() {
        Ok(None)
    } else {
        Ok(Some(v.to_string()))
    }
}

fn rr3_panel_show(path: &Path) -> Result<String, String> {
    if let Some(t) = rr3_panel_tok_of(std::env::var_os(RR3_PANEL_TOKEN_ENV))? {
        return Ok(format!("环境变量 {RR3_PANEL_TOKEN_ENV}（已配置）: {t}"));
    }
    let t = rr3_panel_read(path)
        .map_err(|e| format!("读 {} 失败: {e}（需 sudo 或面板未初始化）", path.display()))?;
    let t = t.trim();
    if t.is_empty() {
        return Err(format!("{} 为空", path.display()));
    }
    Ok(t.to_string())
}

fn rr3_panel_rotate(path: &Path) -> Result<String, String> {
    let token = rr3_panel_hex(32)?;
    rr3_panel_write(path, &token)?;
    Ok(format!(
        "已轮换面板令牌: {}（0600；重启 rrd 生效）",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rr3-panel-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("panel-token")
    }

    #[test]
    fn panel_env_bad_named() {
        assert_eq!(rr3_panel_tok_of(None).unwrap(), None);
        assert_eq!(rr3_panel_tok_of(Some("  ".into())).unwrap(), None);
        assert_eq!(
            rr3_panel_tok_of(Some(" tok ".into())).unwrap(),
            Some("tok".into())
        );
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;
            let bad = OsString::from_vec(vec![0xff]);
            let e = rr3_panel_tok_of(Some(bad)).unwrap_err();
            assert!(
                e.contains(RR3_PANEL_TOKEN_ENV) && e.contains("非 UTF-8"),
                "{e}"
            );
        }
    }

    #[test]
    fn panel_token_path_show_rotate() {
        let p = tmp("ops");
        let s = p.display().to_string();
        let args = |a: &str| {
            vec![
                "token".to_string(),
                a.to_string(),
                "--file".to_string(),
                s.clone(),
            ]
        };
        assert_eq!(rr3_panel_run(&args("--path")).unwrap(), s);
        assert!(rr3_panel_run(&args("--show")).is_err());
        rr3_panel_run(&args("--rotate")).unwrap();
        let t1 = rr3_panel_run(&args("--show")).unwrap();
        assert_eq!(t1.len(), 64);
        rr3_panel_run(&args("--rotate")).unwrap();
        let t2 = rr3_panel_run(&args("--show")).unwrap();
        assert_ne!(t1, t2);
        let meta = std::fs::metadata(&p).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert!(
            !p.with_extension("tmp").exists(),
            "原子换写后不得残留 tmp（旧实现 chmod 失败会留 0644 令牌残档）"
        );
        let bad_sub = vec!["bad".to_string()];
        assert!(rr3_panel_run(&bad_sub)
            .unwrap_err()
            .contains("未知 panel 子命令 bad"));
        let bad_act = vec!["token".to_string(), "--bad".to_string()];
        assert!(rr3_panel_run(&bad_act)
            .unwrap_err()
            .contains("未知动作 --bad"));
        let no_act = vec!["token".to_string()];
        assert!(rr3_panel_run(&no_act).unwrap_err().contains("缺动作"));
        assert!(rr3_panel_run(&[]).unwrap_err().contains("用法"));
        let typo = vec![
            "token".to_string(),
            "--rotate".to_string(),
            "--files".to_string(),
            s.clone(),
        ];
        assert!(
            rr3_panel_run(&typo)
                .unwrap_err()
                .contains("未知参数 --files"),
            "拼错开关不得静默落到缺省令牌文件去轮换"
        );
        let dup = vec![
            "token".to_string(),
            "--path".to_string(),
            "--file".to_string(),
            s.clone(),
            "--file".to_string(),
            s.clone(),
        ];
        assert!(rr3_panel_run(&dup).unwrap_err().contains("--file 重复"));
        let sw = vec![
            "token".to_string(),
            "--rotate".to_string(),
            "--file".to_string(),
            "--show".to_string(),
        ];
        assert!(
            rr3_panel_run(&sw).unwrap_err().contains("--file 缺路径"),
            "缺值吞动作开关不得被当路径去轮换"
        );
        let empty = vec![
            "token".to_string(),
            "--rotate".to_string(),
            "--file".to_string(),
            String::new(),
        ];
        assert!(
            rr3_panel_run(&empty).unwrap_err().contains("--file 缺路径"),
            "空 --file 不得落到当前目录 tmp 去轮换"
        );
    }

    /// 环境变量令牌路径：未设走缺省；空白/非 UTF-8 点名拒，不回落缺省。
    #[test]
    fn panel_env_shape_rej() {
        let def = rr3_panel_env(None).unwrap();
        assert_eq!(def, PathBuf::from(RR3_PANEL_TOKEN_FILE_DEFAULT));
        let ok = rr3_panel_env(Some(std::ffi::OsString::from(" /tmp/tok "))).unwrap();
        assert_eq!(ok, PathBuf::from("/tmp/tok"));
        let e = rr3_panel_env(Some(std::ffi::OsString::from("   "))).unwrap_err();
        assert!(
            e.contains(RR3_PANEL_TOKEN_FILE_ENV) && e.contains("拒绝回落"),
            "{e}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad = std::ffi::OsString::from_vec(vec![0xff, b'x']);
            assert!(rr3_panel_env(Some(bad)).is_err());
        }
    }

    /// 令牌路径为非普通文件（FIFO）时 --show 须立即拒，不得阻塞。
    #[cfg(unix)]
    #[test]
    fn panel_fifo_show_rejected() {
        let dir = std::env::temp_dir().join(format!("rr3-panel-fifo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("panel-token");
        let ok = std::process::Command::new("mkfifo")
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        let args = vec![
            "token".to_string(),
            "--show".to_string(),
            "--file".to_string(),
            p.display().to_string(),
        ];
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(rr3_panel_run(&args));
        });
        let got = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("FIFO 令牌路径不得阻塞 --show");
        let e = got.expect_err("FIFO 必须拒读");
        assert!(e.contains("不是普通文件"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
