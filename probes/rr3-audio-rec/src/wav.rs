// SPDX-License-Identifier: Apache-2.0
//! wav 落盘面：头构造、建档、恢复头/真头的位置改写。

use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::sync::atomic::Ordering;

use crate::state::WatchState;

/// wav 头（44B PCM RIFF；s16le 双通道，rate 由调用方按**实测率**给定）。
/// 字段为 u32/u16 位宽：超界饱和而不回绕（坏 rate 不 panic、不写出绕回小值）。
pub(crate) fn wav_header(data_len: u32, channels: u16, rate: u32, bits: u16) -> [u8; 44] {
    let byte_rate = (u64::from(rate) * u64::from(channels) * u64::from(bits) / 8)
        .min(u64::from(u32::MAX)) as u32;
    let block_align = ((u32::from(channels) * u32::from(bits)) / 8).min(u32::from(u16::MAX)) as u16;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&36u32.saturating_add(data_len).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&block_align.to_le_bytes());
    h[34..36].copy_from_slice(&bits.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_len.to_le_bytes());
    h
}

/// RIFF 可表示的 data 长度上限（36 + data_len 须落 u32；超 4 GiB 饱和不回绕）。
pub(crate) fn rr3_wav_data_len(disk_bytes: u64) -> u32 {
    disk_bytes.min(u64::from(u32::MAX - 36)) as u32
}

/// 恢复头（data_len 取盘侧写透字节、rate 取本端实测率）。
pub(crate) fn rr3_recover_head(watch: &WatchState) -> [u8; 44] {
    let data_len = rr3_wav_data_len(watch.disk_bytes.load(Ordering::Acquire));
    let rate = watch.rate.load(Ordering::Acquire);
    wav_header(data_len, 2, rate, 16)
}

/// 落盘路径形制门：只放行普通文件或尚不存在的路径（符号链接/非普通文件点名拒，
/// 防建档/补头写穿到别处）。形态不可判（如父目录不可读）交建档报错点名。
pub(crate) fn rr3_out_form(path: &std::path::Path) -> bool {
    let ok = std::fs::symlink_metadata(path).map_or(true, |m| m.file_type().is_file());
    if !ok {
        eprintln!(
            "rr3-audio-rec: 落盘路径不是普通文件或为符号链接（拒绝跟随/拒绝打开）: {}",
            path.display()
        );
    }
    ok
}

/// 恢复头位置写（不动游标，与写线程 payload 写无交叠）。
pub(crate) fn rr3_head_patch(out: &std::path::Path, head: &[u8; 44]) -> std::io::Result<()> {
    if !rr3_out_form(out) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "落盘路径形制拒",
        ));
    }
    OpenOptions::new()
        .write(true)
        .open(out)
        .and_then(|f| f.write_all_at(head, 0))
}

/// 占位头改写为实测真头（写失败即整进程退）。
pub(crate) fn rr3_head_write(out_path: &std::path::Path, data_len: u32, measured: u32) {
    let head = wav_header(data_len, 2, measured, 16);
    if let Err(e) = rr3_head_patch(out_path, &head) {
        eprintln!("rr3-audio-rec: wav 补头失败 {}: {e}", out_path.display());
        std::process::exit(1);
    }
}

/// wav 建档（失败即退 1，文案逐字保留）。
pub(crate) fn rr3_wav_create(out_path: &std::path::Path) -> File {
    if !rr3_out_form(out_path) {
        std::process::exit(1);
    }
    File::create(out_path).unwrap_or_else(|e| {
        eprintln!("rr3-audio-rec: wav 建档失败 {}: {e}", out_path.display());
        std::process::exit(1);
    })
}
