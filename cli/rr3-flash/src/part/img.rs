// SPDX-License-Identifier: Apache-2.0
//! ESP32 整片镜像 0x8000 内嵌分区表读取（S43）：32 字节条目解析与 MD5 终止。

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{Rr3Part, RR3_PART_MAGIC, RR3_PART_MAX, RR3_PART_MD5, RR3_PART_OFF};
use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY};

fn rr3_part_row(chunk: &[u8]) -> Result<Rr3Part, Rr3Err> {
    let magic = u16::from_le_bytes([chunk[0], chunk[1]]);
    if magic != RR3_PART_MAGIC {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("分区表条目魔数非法: 0x{magic:04x}"),
            "镜像 0x8000 不是有效 ESP 分区表",
        ));
    }
    let name = String::from_utf8_lossy(&chunk[12..28])
        .trim_end_matches('\0')
        .trim()
        .to_string();
    let le = |o: usize| {
        u64::from(u32::from_le_bytes([
            chunk[o],
            chunk[o + 1],
            chunk[o + 2],
            chunk[o + 3],
        ]))
    };
    Ok(Rr3Part {
        name,
        ptype: chunk[2],
        subtype: chunk[3],
        offset: le(4),
        size: le(8),
    })
}

fn rr3_open_at(path: &Path) -> Result<std::fs::File, Rr3Err> {
    let mut f = crate::manifest::rr3_open_art(path, RR3_INTEGRITY, "整片镜像", "确认制品路径可读")?;
    f.seek(SeekFrom::Start(RR3_PART_OFF)).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("整片镜像定位 0x8000 失败: {e}"),
            "镜像过短或损坏",
        )
    })?;
    Ok(f)
}

fn rr3_take_all(f: std::fs::File) -> Result<Vec<u8>, Rr3Err> {
    let mut buf = Vec::with_capacity(RR3_PART_MAX);
    f.take(RR3_PART_MAX as u64)
        .read_to_end(&mut buf)
        .map_err(|e| {
            rr3_err(
                RR3_INTEGRITY,
                format!("读整片镜像分区表失败: {e}"),
                "确认制品完整",
            )
        })?;
    Ok(buf)
}

fn rr3_part_raw(path: &Path) -> Result<Vec<u8>, Rr3Err> {
    rr3_open_at(path).and_then(rr3_take_all)
}

fn rr3_is_end(chunk: &[u8]) -> bool {
    u16::from_le_bytes([chunk[0], chunk[1]]) == RR3_PART_MD5
}

fn rr3_scan_rows(buf: &[u8]) -> Result<Vec<Rr3Part>, Rr3Err> {
    let mut out = Vec::new();
    let mut ended = false;
    for chunk in buf.chunks_exact(32) {
        if rr3_is_end(chunk) {
            ended = true;
            break;
        }
        out.push(rr3_part_row(chunk)?);
    }
    if !ended {
        return Err(rr3_err(
            RR3_INTEGRITY,
            "整片镜像分区表缺少 MD5 终止条目（截断或表项超 0xC00）",
            "重新构建/拉取完整 merged 制品",
        ));
    }
    Ok(out)
}

fn rr3_rows_done(out: Vec<Rr3Part>) -> Result<Vec<Rr3Part>, Rr3Err> {
    if out.is_empty() {
        return Err(rr3_err(
            RR3_INTEGRITY,
            "整片镜像 0x8000 未发现有效 ESP 分区表",
            "确认 merged 制品为整片镜像而非单 app",
        ));
    }
    Ok(out)
}

pub fn rr3_part_img(path: &Path) -> Result<Vec<Rr3Part>, Rr3Err> {
    rr3_part_raw(path)
        .and_then(|b| rr3_scan_rows(&b))
        .and_then(rr3_rows_done)
}
