// SPDX-License-Identifier: Apache-2.0
//! ota-push 演练（N-33）：假设备复用共享接收状态机复放「宿主推送升级」全链。

use rr_periph_proto::ota::{rr3_ota_parse, Rr3OtaReq, Rr3OtaRx};
use serde_json::Value as Json;

use super::rr3_run;
use crate::err::{RR3_FLASH, RR3_INTEGRITY, RR3_USAGE};
use crate::ota::{rr3_ota_push, Rr3OtaOut};

/// 假 S3 full 板：行面协议 + 共享 `Rr3OtaRx` + 模拟 flash 字节。
struct FakeDev {
    rx: Option<Rr3OtaRx>,
    flash: Vec<u8>,
    staged: bool,
    rebooted: bool,
    drop_seq: Option<u32>,
    fail_seq: Option<u32>,
    fail_end: bool,
    abort_seen: bool,
}

impl FakeDev {
    fn new() -> Self {
        Self {
            rx: None,
            flash: Vec::new(),
            staged: false,
            rebooted: false,
            drop_seq: None,
            fail_seq: None,
            fail_end: false,
            abort_seen: false,
        }
    }

    fn xfer(&mut self, line: &str) -> Result<String, String> {
        let req = rr3_ota_parse(line)?;
        match req {
            Rr3OtaReq::Begin { total, crc32 } => {
                let rx = Rr3OtaRx::rr3_begin(total, crc32)?;
                self.rx = Some(rx);
                self.flash.clear();
                self.staged = false;
                self.rebooted = false;
                Ok(format!("OK ota begin total={total}"))
            }
            Rr3OtaReq::Data { seq, data } => self.xfer_data(seq, &data),
            Rr3OtaReq::End => self.xfer_end(),
            Rr3OtaReq::Abort => {
                self.rx = None;
                self.abort_seen = true;
                Ok("OK ota abort".into())
            }
            Rr3OtaReq::Reboot => {
                if !self.staged {
                    return Ok("ERR ota 未切槽".into());
                }
                self.rebooted = true;
                Ok("OK ota reboot".into())
            }
            Rr3OtaReq::Status => Ok("OK ota status running=ota_0".into()),
        }
    }

    fn xfer_data(&mut self, seq: u32, data: &[u8]) -> Result<String, String> {
        if self.fail_seq == Some(seq) {
            return Ok("ERR ota seq 不符（演练注入）".into());
        }
        let Some(rx) = self.rx.as_mut() else {
            return Ok("ERR ota 无进行中会话".into());
        };
        let flash = &mut self.flash;
        let recv = rx.rr3_data(seq, data, |b| {
            flash.extend_from_slice(b);
            Ok(())
        })?;
        if self.drop_seq == Some(seq) {
            self.drop_seq = None;
            return Err("模拟 ACK 丢失".into());
        }
        Ok(format!("OK ota data seq={} recv={recv}", rx.rr3_seq()))
    }

    fn xfer_end(&mut self) -> Result<String, String> {
        if self.fail_end {
            return Ok("ERR ota CRC32 不符（演练注入）".into());
        }
        let Some(rx) = self.rx.as_mut() else {
            return Ok("ERR ota 无进行中会话".into());
        };
        rx.rr3_end()?;
        self.staged = true;
        Ok("OK ota staged next=OTA_REBOOT".into())
    }
}

fn drill_image() -> Vec<u8> {
    (0..(256 * 20 + 123) as u32)
        .map(|i| (i.wrapping_mul(37) % 251) as u8)
        .collect()
}

#[test]
fn ota_push_drill_ok() {
    let img = drill_image();
    let mut dev = FakeDev::new();
    dev.drop_seq = Some(4); // 第 5 片丢一次 ACK：宿主重发上一片，板侧幂等不重写
    let out = rr3_ota_push(&img, &mut |l| dev.xfer(l)).unwrap();
    assert_eq!(
        out,
        Rr3OtaOut {
            bytes: img.len(),
            chunks: 21,
            crc32: rr_periph_proto::ota::rr3_ota_crc(&img),
        }
    );
    assert_eq!(dev.flash, img, "落盘字节必须与镜像逐字节一致");
    assert!(dev.staged && dev.rebooted, "必须完成切槽与复位");
    assert!(!dev.abort_seen, "成功路径不得触发 ABORT");
}

#[test]
fn ota_push_rejects_crc() {
    let img = drill_image();
    let mut dev = FakeDev::new();
    dev.fail_end = true;
    let e = rr3_ota_push(&img, &mut |l| dev.xfer(l)).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("end") || e.msg.contains("CRC32"), "{e:?}");
    assert!(!dev.staged && !dev.rebooted);
    assert!(dev.abort_seen, "END 被拒后必须尽力 ABORT 清理板侧会话");
}

#[test]
fn ota_push_rejects_bad_seq() {
    let img = drill_image();
    let mut dev = FakeDev::new();
    dev.fail_seq = Some(2);
    let e = rr3_ota_push(&img, &mut |l| dev.xfer(l)).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("seq=2"), "{e:?}");
    assert!(dev.abort_seen && !dev.staged);
}

#[test]
fn ota_cli_check_only() {
    let dir = super::rr3_tmp("ota-check");
    let img = dir.join("app.bin");
    let data: Vec<u8> = (0..300u32).map(|i| (i % 199) as u8).collect();
    std::fs::write(&img, &data).unwrap();
    let p = img.to_str().unwrap();
    let out = rr3_run(&["ota-push", "--image", p, "--check-only", "--json"]).unwrap();
    let v: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["command"], "ota-push");
    assert_eq!(v["bytes"], 300);
    assert_eq!(v["chunks"], 2);
    assert_eq!(
        v["crc32"],
        format!("{:08x}", rr_periph_proto::ota::rr3_ota_crc(&data))
    );
    let txt = rr3_run(&["ota-push", "--image", p, "--check-only"]).unwrap();
    assert!(txt.contains("PASS") && txt.contains("300B"), "{txt}");
    let empty = dir.join("empty.bin");
    std::fs::write(&empty, []).unwrap();
    let e = rr3_run(&[
        "ota-push",
        "--image",
        empty.to_str().unwrap(),
        "--check-only",
    ])
    .unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    let e = rr3_run(&["ota-push", "--check-only"]).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    let e = rr3_run(&["ota-push", "--image", p]).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
}

/// 有界读与普通文件形制门（S49-421）：超上限稀疏大文件须只读上限 +1 即拒，
/// 符号链接须拒且不跟随（旧实现 `std::fs::read` 整文件分配且跟链/阻塞）。
#[test]
fn ota_read_bounded_and_regular() {
    let dir = super::rr3_tmp("ota-bound");
    let big = dir.join("big.bin");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(1 << 30).unwrap();
    let e = rr3_run(&["ota-push", "--image", big.to_str().unwrap(), "--check-only"]).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("OTA 镜像长度非法"), "{e:?}");

    let ok = dir.join("app.bin");
    std::fs::write(&ok, [1u8; 64]).unwrap();
    let link = dir.join("link.bin");
    std::os::unix::fs::symlink(&ok, &link).unwrap();
    let e = rr3_run(&[
        "ota-push",
        "--image",
        link.to_str().unwrap(),
        "--check-only",
    ])
    .unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("不是普通文件"), "{e:?}");
}

/// 串口层端到端演练（Linux PTY 假板）：走真实 `Rr3OtaPort`（raw/非阻塞/行读写）
/// + 共享 `Rr3OtaRx` 假板，验证宿主 `ota-push` 全链在串口传输下也成立。
#[cfg(target_os = "linux")]
#[test]
fn ota_serial_drill() {
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    use std::sync::{Arc, Mutex};

    let (mut master, mut slave) = (0i32, 0i32);
    // SAFETY：openpty 输出两个有效 fd；termp/winp 传 null 用默认。
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(rc, 0, "openpty 失败");
    let slave_path = std::fs::read_link(format!("/proc/self/fd/{slave}")).unwrap();
    // SAFETY：fd 由 openpty 创建且未重复关闭；转 File 托管生命周期。
    let mut master_f = unsafe { std::fs::File::from_raw_fd(master) };
    let _hold = unsafe { std::fs::File::from_raw_fd(slave) };
    let dev = Arc::new(Mutex::new(FakeDev::new()));
    let dev2 = dev.clone();
    let handle = std::thread::spawn(move || {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            match master_f.read(&mut chunk) {
                Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                _ => break,
            }
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let raw: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&raw[..raw.len() - 1])
                    .trim_end_matches('\r')
                    .to_string();
                let resp = dev2.lock().unwrap().xfer(&line);
                if let Ok(r) = resp {
                    let _ = master_f.write_all(format!("{r}\n").as_bytes());
                    let _ = master_f.flush();
                    if line == "OTA REBOOT" && r.starts_with("OK") {
                        // 留窗让宿主读走应答后再关 master（PTY 先关会让 slave 读 EIO）。
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        return;
                    }
                }
            }
        }
    });
    let dir = super::rr3_tmp("ota-serial");
    let img = dir.join("app.bin");
    let data = drill_image();
    std::fs::write(&img, &data).unwrap();
    let out = rr3_run(&[
        "ota-push",
        "--image",
        img.to_str().unwrap(),
        "--port",
        slave_path.to_str().unwrap(),
        "--baud",
        "115200",
        "--timeout",
        "5",
        "--json",
    ])
    .unwrap();
    handle.join().unwrap();
    let v: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["bytes"], data.len());
    assert_eq!(v["rebooted"], true);
    let d = dev.lock().unwrap();
    assert_eq!(d.flash, data, "串口链路落盘字节必须逐字节一致");
    assert!(d.staged && d.rebooted);
}

/// ota-push 参数面 fail-closed（S49-468）：0 波特率/0 或超上界超时须在触串口前拒。
#[test]
fn ota_bad_baud_timeout() {
    let dir = super::rr3_tmp("ota-args");
    let img = dir.join("app.bin");
    std::fs::write(&img, drill_image()).unwrap();
    let p = img.to_str().unwrap();
    for (flag, val, needle) in [
        ("--baud", "0", "--baud 须为正整数"),
        ("--timeout", "0", "--timeout 须为 1..=86400"),
        ("--timeout", "999999999", "--timeout 须为 1..=86400"),
    ] {
        let e = rr3_run(&["ota-push", "--image", p, "--port", "/dev/null", flag, val]).unwrap_err();
        assert_eq!(e.code, RR3_USAGE, "{flag} {val}");
        assert!(e.msg.contains(needle), "{flag} {val}: {}", e.msg);
    }
}
