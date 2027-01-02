// SPDX-License-Identifier: Apache-2.0
//! 启动验证串口/日志读面（`boot` 子模块）：字符设备 O_NOCTTY|O_NONBLOCK 开口、
//! raw 8N1 目标波特率、DTR/RTS 释放、EAGAIN 有界轮询；命中全部正标记或任一负标记
//! 即提前收尾，不必干等完整 timeout。

use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::err::{rr3_err, Rr3Err, RR3_VERIFY_BOOT};
use crate::manifest::rr3_read_cap;

/// 打开串口读面（linux/macOS）：字符设备走 O_NOCTTY|O_NONBLOCK 开口（隔离型
/// USB-TTL 载波悬空时阻塞 open 永挂）→ raw 8N1 + 目标波特率（裸 open 的 tty 停在
/// 规范模式与缺省速率，启动日志只会读成乱码）→ 释放 DTR/RTS（CH340 等
/// 适配器上置位会拉低 EN/GPIO0，日志可读后转噪声）；FIFO/常规文件夹具不配。
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn rr3_port_open(p: &Path, baud: u32) -> std::io::Result<std::fs::File> {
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
pub(super) fn rr3_port_open(p: &Path, _baud: u32) -> std::io::Result<std::fs::File> {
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

pub(super) fn rr3_boot_stop(text: &str, pos: &[String], neg: &[String]) -> bool {
    let hit = |m: &String| text.contains(m.as_str());
    pos.iter().all(hit) || neg.iter().any(hit)
}

fn rr3_port_hit(buf: &Arc<Mutex<Vec<u8>>>, pos: &[String], neg: &[String]) -> bool {
    let g = buf.lock().unwrap_or_else(|e| e.into_inner());
    let text = String::from_utf8_lossy(&g);
    rr3_boot_stop(&text, pos, neg)
}

fn rr3_port_step(
    f: &mut std::fs::File,
    buf: &Arc<Mutex<Vec<u8>>>,
    chunk: &mut [u8; 4096],
    deadline: Instant,
    pos: &[String],
    neg: &[String],
) -> bool {
    match f.read(chunk) {
        Ok(0) => false,
        Ok(n) => {
            rr3_port_take(buf, &chunk[..n]);
            !rr3_port_hit(buf, pos, neg)
        }
        Err(e) if rr3_port_retry(&e) => rr3_port_wait(deadline),
        Err(_) => false,
    }
}

fn rr3_port_pump(
    mut f: std::fs::File,
    buf: &Arc<Mutex<Vec<u8>>>,
    deadline: Instant,
    pos: &[String],
    neg: &[String],
) -> bool {
    let mut chunk = [0u8; 4096];
    while rr3_port_step(&mut f, buf, &mut chunk, deadline, pos, neg) {}
    rr3_port_hit(buf, pos, neg)
}

fn rr3_miss(text: &str, pos: &[String]) -> String {
    let v: Vec<&str> = pos
        .iter()
        .filter(|m| !text.contains(m.as_str()))
        .map(String::as_str)
        .collect();
    if v.is_empty() {
        "(无)".to_string()
    } else {
        v.join(",")
    }
}

fn rr3_neg(text: &str, neg: &[String]) -> String {
    let v: Vec<&str> = neg
        .iter()
        .filter(|m| text.contains(m.as_str()))
        .map(String::as_str)
        .collect();
    if v.is_empty() {
        "(无)".to_string()
    } else {
        v.join(",")
    }
}

fn rr3_port_start(
    path: &Path,
    baud: u32,
    timeout_s: u64,
    buf: &Arc<Mutex<Vec<u8>>>,
    pos: &[String],
    neg: &[String],
) -> mpsc::Receiver<Result<bool, String>> {
    let (tx, rx) = mpsc::channel::<Result<bool, String>>();
    let (p, b) = (path.to_path_buf(), Arc::clone(buf));
    let (tpos, tneg) = (pos.to_vec(), neg.to_vec());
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
        let hit = rr3_port_pump(f, &b, deadline, &tpos, &tneg);
        let _ = tx.send(Ok(hit));
    });
    rx
}

fn rr3_port_drain(
    rx: &mpsc::Receiver<Result<bool, String>>,
    port: &str,
    baud: u32,
    timeout_s: u64,
) -> Result<bool, Rr3Err> {
    match rx.recv_timeout(Duration::from_secs(timeout_s.max(1))) {
        Ok(Err(e)) => Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!("串口 {port}（波特 {baud}）打开失败: {e}"),
            "检查 --port 设备路径/权限/接线与波特率；保留串口现场后重试",
        )),
        Ok(Ok(hit)) => Ok(!hit),
        Err(_) => Ok(true),
    }
}

fn rr3_port_result(
    port: &str,
    timeout_s: u64,
    baud: u32,
    text: String,
    timed_out: bool,
    pos: &[String],
    neg: &[String],
) -> Result<String, Rr3Err> {
    if text.is_empty() {
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!("串口 {port}（波特 {baud}）在 {timeout_s}s 内超时/未返回可判定启动输出"),
            "检查接线/波特率/供电；保留串口现场后重试",
        ));
    }
    if timed_out && !rr3_boot_stop(&text, pos, neg) {
        return Err(rr3_err(
            RR3_VERIFY_BOOT,
            format!(
                "串口 {port}（波特 {baud}）在 {timeout_s}s 内超时未满足启动判据（缺标记={} 命中负标记={}）",
                rr3_miss(&text, pos),
                rr3_neg(&text, neg)
            ),
            "检查接线/波特率/板子启动进度；保留串口现场后重试",
        ));
    }
    Ok(text)
}

pub(super) fn rr3_read_port(
    port: &str,
    timeout_s: u64,
    baud: u32,
    pos: &[String],
    neg: &[String],
) -> Result<String, Rr3Err> {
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
    let rx = rr3_port_start(path, baud, timeout_s, &buf, pos, neg);
    let timed_out = rr3_port_drain(&rx, port, baud, timeout_s)?;
    let text = String::from_utf8_lossy(&buf.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
    rr3_port_result(port, timeout_s, baud, text, timed_out, pos, neg)
}

#[cfg(test)]
mod tests {
    use super::{rr3_boot_stop, rr3_port_drain};
    use std::sync::mpsc;

    /// 泵收尾结果映射：未命中收尾须判超时（否则串口截止时丢掉超时点名文案）。
    #[test]
    fn drain_maps_pump_exit_to_timeout() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(false)).unwrap();
        assert!(
            rr3_port_drain(&rx, "/dev/null", 115_200, 1).unwrap(),
            "泵无命中收尾须判超时"
        );
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(true)).unwrap();
        assert!(
            !rr3_port_drain(&rx, "/dev/null", 115_200, 1).unwrap(),
            "命中收尾不得判超时"
        );
    }

    fn marks() -> (Vec<String>, Vec<String>) {
        (
            vec![
                "[periph] surface=esp-rs-std".into(),
                "[periph] chip=esp32 ".into(),
                "[periph] boot stage=ready".into(),
            ],
            vec!["启动失败".into(), "显式停机".into()],
        )
    }

    #[test]
    fn rt_wait_ready() {
        let (pos, neg) = marks();
        let mut text = String::new();
        for chunk in [
            "[periph] surface=esp-rs-std crate=esp32-periph-base\n",
            "[periph] chip=esp32 pins=classic\n",
            "[periph] capabilities features=esp32,voice-local degraded=none\n",
        ] {
            text.push_str(chunk);
            assert!(!rr3_boot_stop(&text, &pos, &neg), "就绪前不得早停: {text}");
        }
        text.push_str("[periph] boot stage=ready\n");
        assert!(rr3_boot_stop(&text, &pos, &neg), "最终就绪齐备须收尾");
    }

    #[test]
    fn rt_halt_stops() {
        let (pos, neg) = marks();
        let text = "[periph] surface=esp-rs-std x\n[periph] chip=esp32 pins=classic\n\
                    [periph] 启动失败：stage=hw code=i2c0 free=1B detail=x\n";
        assert!(rr3_boot_stop(text, &pos, &neg), "中途 halt 须立即判负收尾");
        assert!(!rr3_boot_stop(
            "[periph] surface=esp-rs-std x\n",
            &pos,
            &neg
        ));
    }
}
