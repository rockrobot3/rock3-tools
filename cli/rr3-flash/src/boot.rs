// SPDX-License-Identifier: Apache-2.0
//! ESP32 启动验证（S43-3）：串口/日志读取、清单标记判据与 JSON 报告。
//! 判据真值来自清单 `[verify]`：boot_markers 全在、negative_markers 全不在。

use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::cmds::Rr3Plan;
use crate::err::{rr3_err, Rr3Err, RR3_MANIFEST, RR3_USAGE, RR3_VERIFY_BOOT};
use crate::manifest::rr3_read_cap;

fn rr3_boot_list(v: Option<&toml::value::Table>, key: &str) -> Vec<String> {
    v.and_then(|t| t.get(key))
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn rr3_boot_doc(raw: &str) -> Result<(Vec<String>, Vec<String>), Rr3Err> {
    let doc: toml::Value = toml::from_str(raw).map_err(|e| {
        rr3_err(
            RR3_MANIFEST,
            format!("清单 TOML 解析失败: {e}"),
            "检查清单语法",
        )
    })?;
    let v = doc.get("verify").and_then(|x| x.as_table());
    let pos = rr3_boot_list(v, "boot_markers");
    let neg = rr3_boot_list(v, "negative_markers");
    if pos.is_empty() || pos.iter().chain(neg.iter()).any(|m| m.is_empty()) {
        return Err(rr3_err(
            RR3_MANIFEST,
            "清单 [verify].boot_markers 缺失/为空或含空串（缺正标记即 fail-closed）",
            "补齐 verify.boot_markers/negative_markers 并重新签名",
        ));
    }
    Ok((pos, neg))
}

/// 打开串口读面（linux/macOS）：字符设备走 O_NOCTTY|O_NONBLOCK 开口（隔离型
/// USB-TTL 载波悬空时阻塞 open 永挂）→ raw 8N1 + 目标波特率（裸 open 的 tty 停在
/// 规范模式与缺省速率，启动日志只会读成乱码）→ 释放 DTR/RTS（CH340 等
/// 适配器上置位会拉低 EN/GPIO0，日志可读后转噪声）；FIFO/常规文件夹具不配。
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rr3_port_open(p: &Path, baud: u32) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    let is_char = std::fs::metadata(p)?.file_type().is_char_device();
    if !is_char {
        return std::fs::File::open(p);
    }
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(p)?;
    rr3_port_raw(f.as_raw_fd(), baud)?;
    Ok(f)
}

/// 串口读面配置收尾：raw + 目标波特率（复用 rr-ipc 平台 termios 配置），再清
/// DTR/RTS 两线（TIOCMBIC 位掩码）。无 modem 线的虚拟串口回 ENOTTY/EINVAL
/// （无线可清，退化继续），其余错误照常上抛。
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rr3_port_raw(fd: std::os::fd::RawFd, baud: u32) -> std::io::Result<()> {
    rr_ipc::rr3_uart_raw_fd(fd, baud)?;
    let bits: libc::c_int = libc::TIOCM_DTR | libc::TIOCM_RTS;
    // SAFETY：fd 合法；TIOCMBIC 读一个 int 位掩码。
    if unsafe { libc::ioctl(fd, libc::TIOCMBIC as _, &bits) } < 0 {
        let e = std::io::Error::last_os_error();
        if !matches!(e.raw_os_error(), Some(libc::ENOTTY) | Some(libc::EINVAL)) {
            return Err(e);
        }
    }
    Ok(())
}

/// 非 linux/macOS 无串口 termios 配置面：按普通文件打开（仅日志夹具/非串口路径）。
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rr3_port_open(p: &Path, _baud: u32) -> std::io::Result<std::fs::File> {
    std::fs::File::open(p)
}

fn rr3_port_take(buf: &Arc<Mutex<Vec<u8>>>, data: &[u8]) {
    let mut g = buf.lock().unwrap_or_else(|e| e.into_inner());
    let room = 1_048_576usize.saturating_sub(g.len());
    g.extend_from_slice(&data[..data.len().min(room)]);
}

fn rr3_port_retry(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

fn rr3_port_wait(deadline: Instant) -> bool {
    if Instant::now() >= deadline {
        return false;
    }
    std::thread::sleep(Duration::from_millis(5));
    true
}

fn rr3_port_step(
    f: &mut std::fs::File,
    buf: &Arc<Mutex<Vec<u8>>>,
    chunk: &mut [u8; 4096],
    deadline: Instant,
) -> bool {
    match f.read(chunk) {
        Ok(0) => false,
        Ok(n) => {
            rr3_port_take(buf, &chunk[..n]);
            true
        }
        Err(e) if rr3_port_retry(&e) => rr3_port_wait(deadline),
        Err(_) => false,
    }
}

fn rr3_port_pump(mut f: std::fs::File, buf: &Arc<Mutex<Vec<u8>>>, deadline: Instant) {
    let mut chunk = [0u8; 4096];
    while rr3_port_step(&mut f, buf, &mut chunk, deadline) {}
}

fn rr3_read_port(port: &str, timeout_s: u64, baud: u32) -> Result<String, Rr3Err> {
    let path = Path::new(port);
    if path.is_file() {
        return rr3_read_cap(path, 1_048_576).map_err(|e| {
            rr3_err(
                RR3_VERIFY_BOOT,
                format!("启动日志读取失败: {e}"),
                "检查 --port 文件/串口权限",
            )
        });
    }
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    let (p, b) = (path.to_path_buf(), Arc::clone(&buf));
    let deadline = Instant::now() + Duration::from_secs(timeout_s.max(1));
    std::thread::spawn(move || {
        let opened = rr3_port_open(&p, baud);
        if let Err(e) = &opened {
            let _ = tx.send(Err(e.to_string()));
            return;
        }
        let Ok(f) = opened else {
            return;
        };
        rr3_port_pump(f, &b, deadline);
        let _ = tx.send(Ok(()));
    });
    if let Ok(Err(e)) = rx.recv_timeout(Duration::from_secs(timeout_s.max(1))) {
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!("串口 {port}（波特 {baud}）打开失败: {e}"),
            "检查 --port 设备路径/权限/接线与波特率；保留串口现场后重试",
        ));
    }
    let g = buf.lock().unwrap_or_else(|e| e.into_inner());
    let text = String::from_utf8_lossy(&g).into_owned();
    if text.is_empty() {
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!("串口 {port} 在 {timeout_s}s 内未返回可判定启动输出"),
            "检查接线/波特率/供电；保留串口现场后重试",
        ));
    }
    Ok(text)
}

struct Rr3BootEval {
    missing: Vec<String>,
    hit: Vec<String>,
}

fn rr3_boot_eval(text: &str, pos: &[String], neg: &[String]) -> Rr3BootEval {
    let miss = |m: &&String| !text.contains(m.as_str());
    let hits = |m: &&String| text.contains(m.as_str());
    Rr3BootEval {
        missing: pos
            .iter()
            .filter(miss)
            .map(|m| String::from(m.as_str()))
            .collect(),
        hit: neg
            .iter()
            .filter(hits)
            .map(|m| String::from(m.as_str()))
            .collect(),
    }
}

impl Rr3BootEval {
    fn ok(&self) -> bool {
        self.missing.is_empty() && self.hit.is_empty()
    }

    fn list(v: &[String]) -> String {
        if v.is_empty() {
            "(无)".to_string()
        } else {
            v.join(",")
        }
    }
}

fn rr3_boot_report(p: &Rr3Plan, port: &str, markers: usize, baud: u32, ev: &Rr3BootEval) -> Value {
    json!({
        "ok": ev.ok(),
        "command": "verify-boot",
        "target": p.target.id,
        "version": p.manifest.version,
        "port": port,
        "baud": baud,
        "markers": markers,
        "missing_markers": ev.missing,
        "negative_hits": ev.hit.len(),
        "negative_markers_hit": ev.hit,
    })
}

fn rr3_ssh_tool() -> Result<String, Rr3Err> {
    crate::env::rr3_tool_of("RR3_SSH", "ssh")
}

fn rr3_ssh_read(host: &str) -> Result<String, Rr3Err> {
    if host.is_empty() || host.starts_with('-') {
        return Err(rr3_err(
            RR3_USAGE,
            format!("--host 非法（不得为空或以 - 开头）: {host}"),
            "传 user@host 形式的主机名，禁止把 ssh 选项当主机名",
        ));
    }
    let tool = rr3_ssh_tool()?;
    let out = Command::new(&tool)
        .args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=5",
            host,
            "systemctl is-active rrd && rr3-ctl status && cat /proc/version",
        ])
        .output()
        .map_err(|e| {
            rr3_err(
                RR3_VERIFY_BOOT,
                format!("无法启动 {tool}: {e}"),
                "安装 ssh 客户端或使用 --port 串口日志",
            )
        })?;
    if !out.status.success() {
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!("SSH 健康检查失败: {host} 退出 {:?}", out.status.code()),
            "检查主机可达性/密钥/服务状态；保留现场",
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn rr3_boot_src(a: &Rr3Args, timeout: u64, baud: u32) -> Result<(String, String), Rr3Err> {
    let Some(h) = a.val("--host") else {
        let port = a.req("--port")?;
        return Ok((port.to_string(), rr3_read_port(port, timeout, baud)?));
    };
    Ok((h.to_string(), rr3_ssh_read(h)?))
}

fn rr3_boot_write(a: &Rr3Args, rep: &Value) -> Result<(), Rr3Err> {
    let Some(rp) = a.val("--report") else {
        return Ok(());
    };
    let tmp = format!("{rp}.tmp");
    rr_ipc::rr3_atomic_store(Path::new(rp), Path::new(&tmp), rep.to_string().as_bytes()).map_err(
        |e| {
            rr3_err(
                RR3_VERIFY_BOOT,
                format!("报告写入失败: {e}"),
                "检查 --report 目录/权限",
            )
        },
    )?;
    Ok(())
}

fn rr3_boot_line(p: &Rr3Plan, port: &str, markers: usize, baud: u32) -> String {
    format!(
        "启动验证 PASS: target={} version={} port={port} baud={baud} markers={markers}",
        p.target.id, p.manifest.version
    )
}

fn rr3_boot_reply(
    a: &Rr3Args,
    p: &Rr3Plan,
    port: &str,
    rep: &Value,
    markers: usize,
    baud: u32,
) -> String {
    if a.has("--json") {
        rep.to_string()
    } else {
        rr3_boot_line(p, port, markers, baud)
    }
}

/// 超时参数：缺省 90s；在场须 1..=86400 整数（上界防 `Instant + Duration` 溢出 panic）。
fn rr3_boot_timeout(a: &Rr3Args) -> Result<u64, Rr3Err> {
    let Some(raw) = a.val("--timeout") else {
        return Ok(90);
    };
    raw.parse::<u64>()
        .ok()
        .filter(|n| (1..=86_400).contains(n))
        .ok_or_else(|| {
            rr3_err(
                RR3_USAGE,
                format!("--timeout 须为 1..=86400 的整数（收到 {raw}）"),
                "按秒给超时，如 --timeout 90",
            )
        })
}

/// 波特率：缺省取目标契约 verify_baud（RK3566 console 1500000，其余 115200）；
/// `--baud` 在场须为正整数（坏值不得静默回目标缺省）。
fn rr3_boot_baud(p: &Rr3Plan, a: &Rr3Args) -> Result<u32, Rr3Err> {
    let Some(raw) = a.val("--baud") else {
        return Ok(p.target.verify_baud);
    };
    raw.parse::<u32>().ok().filter(|n| *n >= 1).ok_or_else(|| {
        rr3_err(
            RR3_USAGE,
            format!("--baud 须为正整数（收到 {raw}）"),
            "按板级 console 给波特率，如 --baud 1500000",
        )
    })
}

pub fn rr3_esp_vboot(p: &Rr3Plan, a: &Rr3Args) -> Result<String, Rr3Err> {
    let timeout = rr3_boot_timeout(a)?;
    let baud = rr3_boot_baud(p, a)?;
    let (port, text) = rr3_boot_src(a, timeout, baud)?;
    let (pos, neg) = rr3_boot_doc(&p.manifest.raw)?;
    let ev = rr3_boot_eval(&text, &pos, &neg);
    let rep = rr3_boot_report(p, &port, pos.len(), baud, &ev);
    rr3_boot_write(a, &rep)?;
    if !ev.ok() {
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!(
                "启动验证失败: target={} version={} port={port} baud={baud} 缺标记={} 命中负标记={}",
                p.target.id,
                p.manifest.version,
                Rr3BootEval::list(&ev.missing),
                Rr3BootEval::list(&ev.hit)
            ),
            "查看串口日志/报告定位卡点；保留现场",
        ));
    }
    Ok(rr3_boot_reply(a, p, &port, &rep, pos.len(), baud))
}

#[cfg(test)]
mod tests;
