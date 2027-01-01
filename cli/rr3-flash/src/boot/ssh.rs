// SPDX-License-Identifier: Apache-2.0
//! SSH 健康检查传输段（自 `boot.rs` 拆出）：BatchMode 非交互、超时收尾、输出
//! 256KiB 封顶与 fail-closed 错误点名；探针由调用方按目标族选择。

use std::process::Command;

use crate::err::{rr3_err, Rr3Err, RR3_USAGE, RR3_VERIFY_BOOT};

pub(super) fn rr3_ssh_tool() -> Result<String, Rr3Err> {
    crate::env::rr3_tool_of("RR3_SSH", "ssh")
}

pub(super) fn rr3_ssh_probe() -> &'static str {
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

fn rr3_ssh_spawn(host: &str, tool: &str, probe: &str) -> Result<std::process::Child, Rr3Err> {
    use std::process::Stdio;
    Command::new(tool)
        .args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5", host, probe])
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

pub(super) fn rr3_ssh_read(host: &str, secs: u64, probe: &str) -> Result<String, Rr3Err> {
    rr3_ssh_host(host)?;
    let tool = rr3_ssh_tool()?;
    let mut child = rr3_ssh_spawn(host, &tool, probe)?;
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
