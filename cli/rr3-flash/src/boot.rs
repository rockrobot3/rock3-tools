// SPDX-License-Identifier: Apache-2.0
//! 跨目标族启动验证（S43-3 / S49-543）：读取源优先级 `--host`（SSH）> `--port`（串口），
//! 清单 `[verify]` 正标记全在且负标记全不在；失败统一退出码 RR3_VERIFY_BOOT。

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::cmds::Rr3Plan;
use crate::err::{rr3_err, Rr3Err, RR3_MANIFEST, RR3_USAGE, RR3_VERIFY_BOOT};

mod port;

fn rr3_boot_bad(msg: String) -> Rr3Err {
    rr3_err(
        RR3_MANIFEST,
        format!("清单 {msg}"),
        "修正 [verify] 标记为字符串数组并重新签名",
    )
}

fn rr3_boot_list(v: Option<&toml::value::Table>, key: &str) -> Result<Vec<String>, String> {
    let Some(raw) = v.and_then(|t| t.get(key)) else {
        return Ok(Vec::new());
    };
    let Some(arr) = raw.as_array() else {
        return Err(format!("[verify].{key} 须为字符串数组"));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (i, x) in arr.iter().enumerate() {
        let Some(s) = x.as_str() else {
            return Err(format!("[verify].{key}[{i}] 须为字符串"));
        };
        out.push(s.to_string());
    }
    Ok(out)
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
    let pos = rr3_boot_list(v, "boot_markers").map_err(rr3_boot_bad)?;
    let neg = rr3_boot_list(v, "negative_markers").map_err(rr3_boot_bad)?;
    if pos.is_empty() || pos.iter().chain(neg.iter()).any(|m| m.is_empty()) {
        return Err(rr3_err(
            RR3_MANIFEST,
            "清单 [verify].boot_markers 缺失/为空或含空串（缺正标记即 fail-closed）",
            "补齐 verify.boot_markers/negative_markers 并重新签名",
        ));
    }
    Ok((pos, neg))
}

mod caps;
use caps::{rr3_boot_caps, rr3_cap_note};

struct Rr3BootEval {
    missing: Vec<String>,
    hit: Vec<String>,
    caps: serde_json::Map<String, Value>,
    missing_caps: Vec<String>,
}

fn rr3_boot_eval(text: &str, pos: &[String], neg: &[String], target: &str) -> Rr3BootEval {
    let miss = |m: &&String| !text.contains(m.as_str());
    let hits = |m: &&String| text.contains(m.as_str());
    let (caps, missing_caps) = rr3_boot_caps(text);
    let esp = target.starts_with("esp32");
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
        caps,
        missing_caps: if esp { missing_caps } else { Vec::new() },
    }
}

impl Rr3BootEval {
    fn ok(&self) -> bool {
        self.missing.is_empty() && self.hit.is_empty() && self.missing_caps.is_empty()
    }

    fn list(v: &[String]) -> String {
        if v.is_empty() {
            "(无)".to_string()
        } else {
            v.join(",")
        }
    }
}

fn rr3_boot_report(
    p: &Rr3Plan,
    source: &str,
    port: &str,
    markers: usize,
    baud: u32,
    ev: &Rr3BootEval,
) -> Value {
    json!({
        "ok": ev.ok(),
        "command": "verify-boot",
        "target": p.target.id,
        "version": p.manifest.version,
        "source": source,
        "port": port,
        "baud": baud,
        "markers": markers,
        "missing_markers": ev.missing,
        "negative_hits": ev.hit.len(),
        "negative_markers_hit": ev.hit,
        "capabilities_present": !ev.caps.is_empty(),
        "capabilities": ev.caps,
        "missing_capabilities": ev.missing_caps,
    })
}

fn rr3_ssh_tool() -> Result<String, Rr3Err> {
    crate::env::rr3_tool_of("RR3_SSH", "ssh")
}

fn rr3_ssh_probe() -> &'static str {
    "if command -v systemctl >/dev/null 2>&1; then systemctl is-active rrd; else pidof rrd >/dev/null; fi && rr3-ctl status && cat /proc/version"
}

fn rr3_ssh_wait(
    child: &mut std::process::Child,
    host: &str,
    secs: u64,
) -> Result<std::process::ExitStatus, Rr3Err> {
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(st),
            Ok(None) if start.elapsed() >= std::time::Duration::from_secs(secs) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(rr3_err(
                    RR3_VERIFY_BOOT,
                    format!("SSH 健康检查超时（>{secs}s）: {host}"),
                    "板子可能卡死或 rrd 阻塞：改用 --port 串口看启动输出，或上板查 /proc 与日志",
                ));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(rr3_err(
                    RR3_VERIFY_BOOT,
                    format!("等待 SSH 进程失败: {e}"),
                    "检查主机进程状态后重试",
                ));
            }
        }
    }
}

fn rr3_ssh_host(host: &str) -> Result<(), Rr3Err> {
    if !host.is_empty() && !host.starts_with('-') {
        return Ok(());
    }
    Err(rr3_err(
        RR3_USAGE,
        format!("--host 非法（不得为空或以 - 开头）: {host}"),
        "传 user@host 形式的主机名，禁止把 ssh 选项当主机名",
    ))
}

const RR3_SSH_CAP: u64 = 256 * 1024;

fn rr3_ssh_read_cap(so: std::process::ChildStdout) -> Result<String, String> {
    use std::io::Read;
    let mut buf = Vec::new();
    so.take(RR3_SSH_CAP + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取 SSH 输出失败: {e}"))?;
    if buf.len() as u64 > RR3_SSH_CAP {
        return Err(format!(
            "SSH 输出超长（>{RR3_SSH_CAP}B；远端状态输出异常，检查 rrd/日志面）"
        ));
    }
    String::from_utf8(buf).map_err(|_| "SSH 输出非 UTF-8（检查远端 locale/终端设置）".to_string())
}

fn rr3_ssh_spawn(host: &str, tool: &str) -> Result<std::process::Child, Rr3Err> {
    use std::process::Stdio;
    Command::new(tool)
        .args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=5",
            host,
            rr3_ssh_probe(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            rr3_err(
                RR3_VERIFY_BOOT,
                format!("无法启动 {tool}: {e}"),
                "安装 ssh 客户端或使用 --port 串口日志",
            )
        })
}

fn rr3_ssh_read(host: &str, secs: u64) -> Result<String, Rr3Err> {
    rr3_ssh_host(host)?;
    let tool = rr3_ssh_tool()?;
    let mut child = rr3_ssh_spawn(host, &tool)?;
    let so = child.stdout.take();
    let rd = std::thread::spawn(move || so.map(rr3_ssh_read_cap).unwrap_or(Ok(String::new())));
    let status = rr3_ssh_wait(&mut child, host, secs)?;
    let text = rd
        .join()
        .unwrap_or_else(|_| Err("SSH 输出读取线程异常退出".to_string()))
        .map_err(|m| rr3_err(RR3_VERIFY_BOOT, m, "检查远端状态输出/改用 --port 串口日志"))?;
    rr3_ssh_reply(host, status, text)
}

fn rr3_ssh_reply(
    host: &str,
    status: std::process::ExitStatus,
    text: String,
) -> Result<String, Rr3Err> {
    if status.success() {
        return Ok(text);
    }
    Err(rr3_err(
        RR3_VERIFY_BOOT,
        format!("SSH 健康检查失败: {host} 退出 {:?}", status.code()),
        "检查主机可达性/密钥/服务状态；保留现场",
    ))
}

fn rr3_boot_src(
    a: &Rr3Args,
    timeout: u64,
    baud: u32,
    pos: &[String],
    neg: &[String],
) -> Result<(String, String, String), Rr3Err> {
    if let Some(h) = a.val("--host") {
        return Ok(("ssh".to_string(), h.to_string(), rr3_ssh_read(h, timeout)?));
    }
    if let Some(port) = a.val("--port") {
        let text = port::rr3_read_port(port, timeout, baud, pos, neg)?;
        return Ok(("serial".to_string(), port.to_string(), text));
    }
    Err(rr3_err(
        RR3_USAGE,
        "缺少读取源：--host 与 --port 至少给一个（优先级：--host SSH > --port 串口）",
        "SSH 传 --host user@board；串口传 --port /dev/ttyUSB0",
    ))
}

/// 报告临时名（S49-423）：固定 `{rp}.tmp` 会被并发写共用中间态（后建者截断/删
/// 前者，rename 把半截文本提成正式报告），且残留目录/异形件会卡死后续写入；
/// pid 唯一名与 bootconf/ota-ctl 同纪律。
fn rr3_boot_tmp(rp: &str) -> String {
    format!("{rp}.{}.tmp", std::process::id())
}

fn rr3_boot_write(a: &Rr3Args, rep: &Value) -> Result<(), Rr3Err> {
    let Some(rp) = a.val("--report") else {
        return Ok(());
    };
    let tmp = rr3_boot_tmp(rp);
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

fn rr3_boot_line(p: &Rr3Plan, source: &str, port: &str, markers: usize, baud: u32) -> String {
    format!(
        "启动验证 PASS: target={} version={} source={source} port={port} baud={baud} markers={markers}",
        p.target.id, p.manifest.version
    )
}

fn rr3_boot_reply(
    a: &Rr3Args,
    p: &Rr3Plan,
    source: &str,
    port: &str,
    rep: &Value,
    markers: usize,
    baud: u32,
) -> String {
    if a.has("--json") {
        rep.to_string()
    } else {
        rr3_boot_line(p, source, port, markers, baud)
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
    let (pos, neg) = rr3_boot_doc(&p.manifest.raw)?;
    let (source, port, text) = rr3_boot_src(a, timeout, baud, &pos, &neg)?;
    let ev = rr3_boot_eval(&text, &pos, &neg, &p.target.id);
    let rep = rr3_boot_report(p, &source, &port, pos.len(), baud, &ev);
    rr3_boot_write(a, &rep)?;
    if !ev.ok() {
        let cap_note = rr3_cap_note(&ev);
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!(
                "启动验证失败: target={} version={} source={source} port={port} baud={baud} 缺标记={} 命中负标记={}{cap_note}",
                p.target.id,
                p.manifest.version,
                Rr3BootEval::list(&ev.missing),
                Rr3BootEval::list(&ev.hit)
            ),
            "查看串口日志/报告定位卡点；保留现场",
        ));
    }
    Ok(rr3_boot_reply(a, p, &source, &port, &rep, pos.len(), baud))
}

#[cfg(test)]
mod tests;
