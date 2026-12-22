// SPDX-License-Identifier: Apache-2.0
//! 块设备受控擦除（S45-3）：复用安全门后全盘清零，并整盘读回确认零值。
//! 门禁失败零写入；系统盘不可绕过；非可移动盘需显式 `--allow-fixed`。

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::block::{rr3_block_gate, Rr3BlockInfo, RR3_CHUNK_BYTES};
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_PERMISSION};

fn rr3_erase_open(info: &Rr3BlockInfo) -> Result<std::fs::File, Rr3Err> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(&info.path)
        .map_err(|e| {
            rr3_err(
                RR3_PERMISSION,
                format!("打开设备写失败: {e}"),
                "检查设备写权限（通常需 root/udev 规则）",
            )
        })
}

fn rr3_erase_zero(dst: &mut std::fs::File, size: u64) -> Result<(), Rr3Err> {
    let mut src = std::io::repeat(0).take(size);
    dst.seek(SeekFrom::Start(0))
        .map_err(|e| rr3_err(RR3_FLASH, format!("设备定位失败: {e}"), "检查设备"))?;
    std::io::copy(&mut src, dst).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("擦除写设备失败: {e}"),
            "检查设备写权限/连接状态；保留现场",
        )
    })?;
    dst.sync_all()
        .map_err(|e| rr3_err(RR3_FLASH, format!("设备刷盘失败: {e}"), "检查设备连接"))
}

fn rr3_erase_scan(dev: &Path, size: u64) -> Result<(), Rr3Err> {
    let mut f = std::fs::File::open(dev).map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("擦除校验打开设备失败: {e}"),
            "检查设备读权限",
        )
    })?;
    let mut buf = vec![0u8; RR3_CHUNK_BYTES];
    let mut left = size;
    while left > 0 {
        let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
        f.read_exact(&mut buf[..want]).map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("擦除读回失败: {e}"),
                "设备断开或读权限不足",
            )
        })?;
        if buf[..want].iter().any(|b| *b != 0) {
            return Err(rr3_err(
                RR3_FLASH,
                "擦除读回校验失败：设备仍含非零数据",
                "检查设备/连接后重试；保留现场",
            ));
        }
        left -= want as u64;
    }
    Ok(())
}

pub fn rr3_block_erase(info: &Rr3BlockInfo, allow_fixed: bool) -> Result<u64, Rr3Err> {
    rr3_block_gate(info, allow_fixed)?;
    if info.size == 0 {
        return Err(rr3_err(
            RR3_FLASH,
            "设备容量为 0，拒绝擦除",
            "确认设备已连接且 sysfs 可读",
        ));
    }
    let mut dst = rr3_erase_open(info)?;
    rr3_erase_zero(&mut dst, info.size)?;
    drop(dst);
    rr3_erase_scan(&info.path, info.size)?;
    Ok(info.size)
}
