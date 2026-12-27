// SPDX-License-Identifier: Apache-2.0
//! RK 工具执行面（S49-475）：rkdeveloptool 子进程输出封顶与失败摘录有界。
//! 与 SSH 健康检查同策（S49-465）：边等边排空防管道互锁，超限点名拒，错误行有界。

use std::process::{Child, Command, Output};

use crate::err::{rr3_err, Rr3Err, RR3_TARGET};

const RR3_RK_CAP: usize = 256 * 1024;

fn rr3_rk_drain<R: std::io::Read>(mut r: R) -> (Vec<u8>, bool) {
    let mut keep = Vec::new();
    let mut buf = [0u8; 4096];
    let mut total = 0usize;
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        total = total.saturating_add(n);
        if keep.len() < RR3_RK_CAP {
            let room = RR3_RK_CAP - keep.len();
            keep.extend_from_slice(&buf[..n.min(room)]);
        }
    }
    (keep, total > RR3_RK_CAP)
}

fn rr3_rk_spawn(tool: &str, args: &[String]) -> std::io::Result<Child> {
    Command::new(tool)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
}

fn rr3_rk_collect(tool: &str, mut child: Child) -> Result<Output, Rr3Err> {
    let so = child.stdout.take();
    let se = child.stderr.take();
    let t1 = std::thread::spawn(move || so.map(rr3_rk_drain).unwrap_or_default());
    let t2 = std::thread::spawn(move || se.map(rr3_rk_drain).unwrap_or_default());
    let status = child.wait().map_err(|e| {
        rr3_err(
            RR3_TARGET,
            format!("等待 {tool} 退出失败: {e}"),
            "检查进程状态与 USB 连接后重试",
        )
    })?;
    let (stdout, o1) = t1.join().unwrap_or_default();
    let (stderr, o2) = t2.join().unwrap_or_default();
    if o1 || o2 {
        return Err(rr3_err(
            RR3_TARGET,
            format!("{tool} 输出超长（>{RR3_RK_CAP}B；检查工具版本/设备状态，勿用异常输出工具）"),
            "确认 rkdeveloptool 为预期版本且设备未异常刷屏后重试",
        ));
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

pub(super) fn rr3_rk_exec(tool: &str, args: &[String]) -> Result<Output, Rr3Err> {
    for attempt in 0..5 {
        match rr3_rk_spawn(tool, args) {
            Ok(child) => return rr3_rk_collect(tool, child),
            Err(e) if attempt < 4 && e.raw_os_error() == Some(26) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => {
                return Err(rr3_err(
                    RR3_TARGET,
                    format!("无法启动 {tool}: {e}"),
                    "安装 rkdeveloptool 或使用 flasher 容器",
                ));
            }
        }
    }
    Err(rr3_err(
        RR3_TARGET,
        format!("无法启动 {tool}: 可执行文件持续忙"),
        "检查是否有并发写入或安装进程占用该工具",
    ))
}

pub(super) fn rr3_rk_excerpt(s: &str) -> String {
    let t = s.trim();
    if t.len() <= 2048 {
        return t.to_string();
    }
    let mut end = 2048;
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…（截断，共 {}B）", &t[..end], t.len())
}
