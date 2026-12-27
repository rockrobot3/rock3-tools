// SPDX-License-Identifier: Apache-2.0
//! `rr3-flash ota-push`（N-33）：宿主经 UART2 桥向 S3 full 推送 OTA 镜像。
//!
//! 协议与接收状态机真值在 `rr_periph_proto::ota`（板侧 `esp32-periph-base`
//! `src/ota.rs` 复用同一份）：本文件只做镜像校验、分片推送、串口收发与重试。
//! 判据：BEGIN 应答、每片 DATA 应答（超时重发上一片，板侧幂等）、END 切槽、
//! REBOOT 复位；任一 `ERR` 即点名退出并尽力 `OTA ABORT` 清理板侧会话。

use std::path::Path;

use rr_periph_proto::ota::{
    rr3_ota_crc, rr3_ota_line_begin, rr3_ota_line_data, RR3_OTA_CHUNK, RR3_OTA_CMD_ABORT,
    RR3_OTA_CMD_END, RR3_OTA_CMD_REBOOT, RR3_OTA_MAX_BYTES,
};
use rr_periph_proto::RR3_BRIDGE_BAUD;
use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY, RR3_USAGE};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod port;

/// 推送摘要（文本/JSON 与演练断言共用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rr3OtaOut {
    pub bytes: usize,
    pub chunks: usize,
    pub crc32: u32,
}

/// 发送一条命令并校验 OK 应答（`ERR` 原文透出，便于定位板侧拒因）。
fn rr3_ota_expect<F>(xfer: &mut F, line: &str, what: &str) -> Result<String, Rr3Err>
where
    F: FnMut(&str) -> Result<String, String>,
{
    let resp = xfer(line).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("OTA {what} 通信失败: {e}"),
            "检查 UART2 接线/波特率/设备是否在 S3 full 固件；重试前先发 OTA ABORT",
        )
    })?;
    if resp.starts_with("OK") {
        return Ok(resp);
    }
    Err(rr3_err(
        RR3_FLASH,
        format!("板侧拒绝 OTA {what}: {resp}"),
        "核对镜像大小/分区表 ota_0/ota_1 槽位与板侧日志 [ota]",
    ))
}

/// 带重试发送（仅通信层错误重试；板侧对重发上一片幂等）。
fn rr3_ota_retry<F>(xfer: &mut F, line: &str, seq: u32) -> Result<String, Rr3Err>
where
    F: FnMut(&str) -> Result<String, String>,
{
    let mut last = String::new();
    for _ in 0..3 {
        let r = match xfer(line) {
            Ok(r) => r,
            Err(e) => {
                last = e;
                continue;
            }
        };
        if r.starts_with("OK") {
            return Ok(r);
        }
        if r.starts_with("ERR") {
            return Err(rr3_err(
                RR3_FLASH,
                format!("板侧拒绝 OTA DATA seq={seq}: {r}"),
                "板侧会话已失效或被拒；重新执行 ota-push",
            ));
        }
        last = r;
    }
    Err(rr3_err(
        RR3_FLASH,
        format!("OTA DATA seq={seq} 重试 3 次仍失败: {last}"),
        "检查串口线/波特率与设备供电；重试会从 BEGIN 重开",
    ))
}

fn rr3_ota_size_ok(img: &[u8]) -> Result<(), Rr3Err> {
    if img.is_empty() || img.len() > RR3_OTA_MAX_BYTES {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!(
                "OTA 镜像长度非法: {}B（须 1..={RR3_OTA_MAX_BYTES}B）",
                img.len()
            ),
            "确认传入的是 ESP32-S3 app .bin（非整片 merged 镜像）",
        ));
    }
    Ok(())
}

/// 纯推送流程（不触串口；宿主演练用假设备复放同一路径）。
pub(crate) fn rr3_ota_push<F>(img: &[u8], xfer: &mut F) -> Result<Rr3OtaOut, Rr3Err>
where
    F: FnMut(&str) -> Result<String, String>,
{
    rr3_ota_size_ok(img)?;
    let crc = rr3_ota_crc(img);
    rr3_ota_expect(xfer, &rr3_ota_line_begin(img.len(), crc), "begin")?;
    let mut chunks = 0usize;
    for (i, chunk) in img.chunks(RR3_OTA_CHUNK).enumerate() {
        let line = rr3_ota_line_data(i as u32, chunk);
        if let Err(e) = rr3_ota_retry(xfer, &line, i as u32) {
            let _ = xfer(RR3_OTA_CMD_ABORT);
            return Err(e);
        }
        chunks += 1;
    }
    if let Err(e) = rr3_ota_expect(xfer, RR3_OTA_CMD_END, "end") {
        let _ = xfer(RR3_OTA_CMD_ABORT);
        return Err(e);
    }
    rr3_ota_expect(xfer, RR3_OTA_CMD_REBOOT, "reboot").map_err(|mut e| {
        e.hint = "镜像已切槽但复位命令失败：可手动复位设备后再验证".into();
        e
    })?;
    Ok(Rr3OtaOut {
        bytes: img.len(),
        chunks,
        crc32: crc,
    })
}

fn rr3_ota_summary(a: &Rr3Args, port: &str, baud: u32, out: &Rr3OtaOut) -> String {
    if a.has("--json") {
        return json!({
            "ok": true,
            "command": "ota-push",
            "port": port,
            "baud": baud,
            "bytes": out.bytes,
            "chunks": out.chunks,
            "crc32": format!("{:08x}", out.crc32),
            "rebooted": true,
        })
        .to_string();
    }
    format!(
        "PASS  ota-push 完成: {}B / {} 片 / crc32={:08x} → 已切槽并复位（port={port} baud={baud}）",
        out.bytes, out.chunks, out.crc32
    )
}

fn rr3_ota_check_only(a: &Rr3Args, path: &Path, img: &[u8]) -> String {
    let crc = rr3_ota_crc(img);
    let chunks = img.len().div_ceil(RR3_OTA_CHUNK);
    if a.has("--json") {
        return json!({
            "ok": true,
            "command": "ota-push",
            "check_only": true,
            "image": path.display().to_string(),
            "bytes": img.len(),
            "chunks": chunks,
            "crc32": format!("{crc:08x}"),
        })
        .to_string();
    }
    format!(
        "PASS  ota-push 预检: {} → {}B / {chunks} 片 / crc32={crc:08x}（--check-only，未触串口）",
        path.display(),
        img.len()
    )
}

fn rr3_ota_baud(a: &Rr3Args) -> Result<u32, Rr3Err> {
    let Some(s) = a.val("--baud") else {
        return Ok(RR3_BRIDGE_BAUD);
    };
    s.parse::<u32>().ok().filter(|n| *n >= 1).ok_or_else(|| {
        rr3_err(
            RR3_USAGE,
            format!("--baud 须为正整数（收到 {s}）"),
            "示例: --baud 1500000",
        )
    })
}

fn rr3_ota_timeout(a: &Rr3Args) -> Result<u64, Rr3Err> {
    let Some(s) = a.val("--timeout") else {
        return Ok(15);
    };
    s.parse::<u64>()
        .ok()
        .filter(|n| (1..=86_400).contains(n))
        .ok_or_else(|| {
            rr3_err(
                RR3_USAGE,
                format!("--timeout 须为 1..=86400 的整数（收到 {s}）"),
                "单位为秒，示例: --timeout 15",
            )
        })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rr3_ota_serial(port: &str, baud: u32, timeout: u64, img: &[u8]) -> Result<Rr3OtaOut, Rr3Err> {
    let mut p = port::Rr3OtaPort::rr3_open(port, baud, timeout)?;
    rr3_ota_push(img, &mut |line| p.rr3_xfer(line))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rr3_ota_serial(port: &str, baud: u32, timeout: u64, _img: &[u8]) -> Result<Rr3OtaOut, Rr3Err> {
    let _ = (port, baud, timeout);
    Err(rr3_err(
        RR3_USAGE,
        "ota-push 串口传输仅支持 linux/macOS 宿主",
        "在 Linux/macOS 宿主执行；Windows 可先用 --check-only 预检",
    ))
}

/// `rr3-flash ota-push --image <app.bin> --port <dev> [--baud <n>] [--timeout <s>] [--check-only] [--json]`
/// 有界读 + 普通文件形制门（S49-421）：`std::fs::read` 无上界且跟链/可阻塞，
/// `--image` 误指整盘镜像、稀疏大文件、符号链接或 FIFO 时先整文件吃内存/挂死，
/// 之后才轮到 `rr3_ota_size_ok` 拒。上限 +1 字节交给 `rr3_ota_size_ok` 点名超界。
fn rr3_ota_read(path: &Path) -> Result<Vec<u8>, Rr3Err> {
    use std::io::Read;
    let mut f = rr_ipc::read::rr3_open_regular(path).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!(
                "OTA 镜像 {} 不可读或不是普通文件: {e}（拒绝符号链接/FIFO/设备，防读穿与阻塞）",
                path.display()
            ),
            "确认 --image 指向 S3 app .bin 普通文件",
        )
    })?;
    let mut img = Vec::new();
    f.by_ref()
        .take(RR3_OTA_MAX_BYTES as u64 + 1)
        .read_to_end(&mut img)
        .map_err(|e| {
            rr3_err(
                RR3_INTEGRITY,
                format!("OTA 镜像读取失败 {}: {e}", path.display()),
                "确认 --image 指向 S3 app .bin 且可读",
            )
        })?;
    Ok(img)
}

enum Rr3OtaPrep {
    Checked(String),
    Run {
        img: Vec<u8>,
        port: String,
        baud: u32,
        timeout: u64,
    },
}

fn rr3_ota_prep(a: &Rr3Args) -> Result<Rr3OtaPrep, Rr3Err> {
    let img_path = a.req("--image")?;
    let path = Path::new(img_path);
    let img = rr3_ota_read(path)?;
    rr3_ota_size_ok(&img)?;
    if a.has("--check-only") {
        return Ok(Rr3OtaPrep::Checked(rr3_ota_check_only(a, path, &img)));
    }
    rr3_ota_run(a, img)
}

/// 真推送参数（镜像已读并校验）：串口/波特率/超时三键。
fn rr3_ota_run(a: &Rr3Args, img: Vec<u8>) -> Result<Rr3OtaPrep, Rr3Err> {
    let port = a.req("--port")?.to_string();
    let baud = rr3_ota_baud(a)?;
    let timeout = rr3_ota_timeout(a)?;
    Ok(Rr3OtaPrep::Run {
        img,
        port,
        baud,
        timeout,
    })
}

pub(crate) fn rr3_cmd_ota(a: &Rr3Args) -> Result<String, Rr3Err> {
    match rr3_ota_prep(a)? {
        Rr3OtaPrep::Checked(s) => Ok(s),
        Rr3OtaPrep::Run {
            img,
            port,
            baud,
            timeout,
        } => {
            let out = rr3_ota_serial(&port, baud, timeout, &img)?;
            Ok(rr3_ota_summary(a, &port, baud, &out))
        }
    }
}
