// SPDX-License-Identifier: Apache-2.0
//! 分块流式拷贝公共件（S49 同流）：边读边算 SHA-256（可选同步 CRC），读/写/EOF
//! 的主体名、提示与错误码由调用方注入，备份与写盘共用同一条拷贝循环。

use std::io::{Read, Write};

use sha2::{Digest, Sha256};

use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_INTEGRITY};

/// 拷贝错误面文案：读/写端主体名、提示与 EOF 错误码。
pub(crate) struct Rr3CopyCtx<'a> {
    pub(crate) read_what: &'a str,
    pub(crate) write_what: &'a str,
    pub(crate) read_hint: &'a str,
    pub(crate) write_hint: &'a str,
    pub(crate) eof_what: &'a str,
    pub(crate) eof_hint: &'a str,
    pub(crate) eof_code: i32,
}

/// 从 src 精确拷贝 len 字节到 dst 并同流摘要；`crc` 非空时同步累进 CRC32。
pub(crate) fn rr3_copy_hash(
    src: &mut std::fs::File,
    dst: &mut std::fs::File,
    len: u64,
    ctx: &Rr3CopyCtx<'_>,
    mut crc: Option<&mut u32>,
) -> Result<[u8; 32], Rr3Err> {
    let mut buf = vec![0u8; 1 << 20];
    let mut left = len;
    let mut hasher = Sha256::new();
    while left > 0 {
        let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
        let n = src.read(&mut buf[..want]).map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("{}失败: {e}", ctx.read_what),
                ctx.read_hint,
            )
        })?;
        if n == 0 {
            return Err(rr3_err(
                ctx.eof_code,
                format!(
                    "{}提前 EOF（已读 {}B，请求 {len}B）",
                    ctx.eof_what,
                    len - left
                ),
                ctx.eof_hint,
            ));
        }
        hasher.update(&buf[..n]);
        if let Some(c) = crc.as_deref_mut() {
            *c = crate::bkmeta::rr3_crc_update(*c, &buf[..n]);
        }
        dst.write_all(&buf[..n]).map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("{}失败: {e}", ctx.write_what),
                ctx.write_hint,
            )
        })?;
        left -= n as u64;
    }
    Ok(hasher.finalize().into())
}

/// 备份读设备→临时件上下文（EOF 归完整性错，CRC 由调用方同步累进）。
pub(crate) fn rr3_bk_copy_ctx() -> Rr3CopyCtx<'static> {
    Rr3CopyCtx {
        read_what: "读设备",
        write_what: "写备份",
        read_hint: "检查设备连接/权限",
        write_hint: "检查 --out 空间/权限",
        eof_what: "设备",
        eof_hint: "检查设备容量/连接；残缺备份不得产出",
        eof_code: RR3_INTEGRITY,
    }
}

/// 镜像→块设备写盘上下文。
pub(crate) fn rr3_blk_copy_ctx() -> Rr3CopyCtx<'static> {
    Rr3CopyCtx {
        read_what: "读镜像",
        write_what: "写设备",
        read_hint: "检查镜像文件可读性",
        write_hint: "检查设备写权限/连接状态；保留现场",
        eof_what: "镜像",
        eof_hint: "重新获取完整镜像",
        eof_code: RR3_FLASH,
    }
}
