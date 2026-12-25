// SPDX-License-Identifier: Apache-2.0
//! 进程与日志原语：带日志起子进程、收尾、套接字/日志有界等待与整行查找。
//! 两份演练（`--brain` / `--chain`）共用；起什么、等哪一句属策略，留在调用侧。

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// 起一个带日志的外部进程（stdout/stderr 共写一份日志；两份演练共用）。
/// 两路经 `try_clone` 共享同一打开描述（偏移共享）：若各自独立打开，stdout 按
/// 自己的旧偏移写回会覆盖 stderr 后写的字节。
pub(crate) fn rr3_spawn_logged(mut cmd: Command, log: &Path, name: &str) -> Result<Child, String> {
    let out = std::fs::File::create(log).map_err(|e| format!("建 {log:?} 失败: {e}"))?;
    let err = out
        .try_clone()
        .map_err(|e| format!("开 {log:?} 失败: {e}"))?;
    cmd.stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .map_err(|e| format!("起 {name} 失败: {e}"))
}

/// `rr3-ctl status` 巡检：`denied_publish = 0` 是"事件真被接受"的线上证据。
/// `denial` 是失败时点名文案（两份演练各自的语境），空 stdout 也会带出。
pub(crate) fn rr3_ctl_denied_zero(
    rrctl: &Path,
    socket: &Path,
    denial: &str,
) -> Result<String, String> {
    let out = Command::new(rrctl)
        .arg("--bus-path")
        .arg(socket)
        .arg("status")
        .output()
        .map_err(|e| format!("跑 rr3-ctl status 失败: {e}"))?;
    let status_out = String::from_utf8_lossy(&out.stdout).into_owned();
    if !status_out.contains("denied_publish = 0") {
        return Err(format!("{denial}\n{status_out}"));
    }
    Ok(status_out)
}

/// 收尾共用：杀光子进程、删总线套接字（--keep 保留现场分支不走这里）
pub(crate) fn rr3_teardown_procs(children: Vec<(String, Child)>, socket: &Path) {
    for (name, mut child) in children {
        let _ = child.kill();
        let _ = child.wait();
        let _ = name;
    }
    let _ = std::fs::remove_file(socket);
}

/// 有界等套接字文件出现（rrd bind 的时序闸门；超时是 drill 自身故障）
pub(crate) fn wait_socket_exists(socket: &Path, deadline: Duration) -> Result<(), String> {
    let t0 = Instant::now();
    while t0.elapsed() < deadline {
        if socket.exists() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "超时（{deadline:?}）：rrd 未 bind 套接字 {socket:?}"
    ))
}

/// 有界等日志出现 needle（--brain 与 --chain 演练共用：等轮次完成/播放/转向留痕）
pub(crate) fn wait_log_contains(
    path: &Path,
    needle: &str,
    deadline: Duration,
) -> Result<String, String> {
    let t0 = Instant::now();
    let mut seen = String::new();
    while t0.elapsed() < deadline {
        if let Some(line) = rr3_log_probe(path, needle, &mut seen) {
            return Ok(line);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!(
        "超时（{deadline:?}）：日志 {path:?} 未出现「{needle}」\n日志尾部:\n{}",
        rr3_log_tail(&seen)
    ))
}

/// 日志尾部：末 15 行，保持原序。
fn rr3_log_tail(seen: &str) -> String {
    seen.lines()
        .rev()
        .take(15)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
}

/// 日志里首个含 `needle` 的行（无则 None）。
/// 完整行查找：**只认以换行收尾的行**——写一半的末行可能缺后半段字段
/// （真实缺陷：brain 分次写「对话轮完成」行，探测在 `tts_pcm_ms=` 处命中，
/// `actions=1` 尚未落盘，演练按"动作数不是 1"误判）。
pub(crate) fn rr3_log_find(s: &str, needle: &str) -> Option<String> {
    for chunk in s.split_inclusive('\n') {
        if !chunk.ends_with('\n') {
            continue;
        }
        let line = chunk.trim_end_matches('\n');
        if line.contains(needle) {
            return Some(line.to_string());
        }
    }
    None
}

/// 读一次日志并找 needle；未命中时把最新全文存进 `seen`（超时尾部用）。
fn rr3_log_probe(path: &Path, needle: &str, seen: &mut String) -> Option<String> {
    use std::io::Read;
    let mut s = String::new();
    let Ok(file) = std::fs::File::open(path) else {
        return None;
    };
    let Ok(_) = file.take(1 << 20).read_to_string(&mut s) else {
        return None;
    };
    let hit = rr3_log_find(&s, needle);
    *seen = s;
    hit
}
