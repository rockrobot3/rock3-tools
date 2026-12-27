// SPDX-License-Identifier: Apache-2.0
//! `ota-push` 串口传输面（linux/macOS）：raw termios 波特配置、非阻塞写重试与
//! 行应答读取（跳过板侧日志行直到 `OK`/`ERR`）。

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use crate::err::{rr3_err, Rr3Err, RR3_FLASH};

fn rr3_wait_io(deadline: Instant, what: &str) -> Result<(), String> {
    if Instant::now() >= deadline {
        return Err(format!("串口{what}超时"));
    }
    std::thread::sleep(Duration::from_millis(2));
    Ok(())
}

fn rr3_write_step(
    file: &mut std::fs::File,
    raw: &[u8],
    off: &mut usize,
    deadline: Instant,
) -> Result<(), String> {
    match file.write(&raw[*off..]) {
        Ok(n) if n > 0 => {
            *off += n;
            Ok(())
        }
        Ok(_) => rr3_wait_io(deadline, "写"),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => rr3_wait_io(deadline, "写"),
        Err(e) => Err(format!("串口写失败: {e}")),
    }
}

fn rr3_take_line(buf: &mut Vec<u8>) -> Option<String> {
    let pos = buf.iter().position(|b| *b == b'\n')?;
    let raw: Vec<u8> = buf.drain(..=pos).collect();
    Some(
        String::from_utf8_lossy(&raw[..raw.len() - 1])
            .trim_end_matches('\r')
            .to_string(),
    )
}

fn rr3_is_resp(line: &str) -> bool {
    line.starts_with("OK") || line.starts_with("ERR")
}

const RR3_OTA_BUF_MAX: usize = 64 * 1024;

fn rr3_read_more(
    file: &mut std::fs::File,
    buf: &mut Vec<u8>,
    chunk: &mut [u8; 512],
) -> Result<(), String> {
    match file.read(chunk) {
        Ok(n) => {
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > RR3_OTA_BUF_MAX {
                return Err(format!(
                    "串口响应行超长（>{RR3_OTA_BUF_MAX}B 未见换行；检查波特率/设备）"
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
        Err(e) => Err(format!("串口读失败: {e}")),
    }
}

pub(super) struct Rr3OtaPort {
    file: std::fs::File,
    timeout: Duration,
    buf: Vec<u8>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Rr3OtaPort {
    pub(super) fn rr3_open(path: &str, baud: u32, timeout_s: u64) -> Result<Self, Rr3Err> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
            .open(path)
            .map_err(|e| {
                rr3_err(
                    RR3_FLASH,
                    format!("串口 {path} 打开失败: {e}"),
                    "检查 --port 设备路径/权限（dialout 组）",
                )
            })?;
        rr_ipc::rr3_uart_raw_fd(file.as_raw_fd(), baud).map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("串口 {path} 波特 {baud} 配置失败: {e}"),
                "确认设备为串口字符设备且波特率受支持",
            )
        })?;
        let bits: libc::c_int = libc::TIOCM_DTR | libc::TIOCM_RTS;
        // SAFETY：fd 合法；TIOCMBIC 读取一个 int 位掩码；无线可设备忽略。
        if unsafe { libc::ioctl(file.as_raw_fd(), libc::TIOCMBIC as _, &bits) } < 0 {
            let e = std::io::Error::last_os_error();
            if !matches!(e.raw_os_error(), Some(libc::ENOTTY) | Some(libc::EINVAL)) {
                return Err(rr3_err(
                    RR3_FLASH,
                    format!("串口 {path} 清 DTR/RTS 失败: {e}"),
                    "检查串口驱动",
                ));
            }
        }
        Ok(Self {
            file,
            timeout: Duration::from_secs(timeout_s.max(1)),
            buf: Vec::new(),
        })
    }

    fn rr3_write_line(&mut self, line: &str) -> Result<(), String> {
        let mut raw = line.as_bytes().to_vec();
        raw.push(b'\n');
        let deadline = Instant::now() + self.timeout;
        let mut off = 0usize;
        while off < raw.len() {
            rr3_write_step(&mut self.file, &raw, &mut off, deadline)?;
        }
        Ok(())
    }

    fn rr3_read_resp(&mut self) -> Result<String, String> {
        let deadline = Instant::now() + self.timeout;
        let mut chunk = [0u8; 512];
        loop {
            if let Some(line) = rr3_take_line(&mut self.buf) {
                if rr3_is_resp(&line) {
                    return Ok(line);
                }
                if !line.is_empty() {
                    eprintln!("[device] {line}");
                }
                continue;
            }
            rr3_read_more(&mut self.file, &mut self.buf, &mut chunk)?;
            if Instant::now() >= deadline {
                return Err(format!("串口响应超时 {}s", self.timeout.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(super) fn rr3_xfer(&mut self, line: &str) -> Result<String, String> {
        self.rr3_write_line(line)?;
        self.rr3_read_resp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 响应行无换行持续涌入须封顶拒（S49-463），不无限涨缓冲。
    #[test]
    fn resp_buf_cap_rej() {
        let p = std::env::temp_dir().join(format!("rr3-port-cap-{}", std::process::id()));
        std::fs::write(&p, vec![b'x'; RR3_OTA_BUF_MAX + 1]).unwrap();
        let mut f = std::fs::File::open(&p).unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 512];
        let mut err = None;
        for _ in 0..200 {
            if let Err(e) = rr3_read_more(&mut f, &mut buf, &mut chunk) {
                err = Some(e);
                break;
            }
        }
        let _ = std::fs::remove_file(&p);
        let e = err.expect("超限必须拒读");
        assert!(e.contains("超长"), "{e}");
    }
}
