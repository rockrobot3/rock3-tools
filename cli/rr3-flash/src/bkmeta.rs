// SPDX-License-Identifier: Apache-2.0
//! 备份元数据与 CRC 校验（0.0.8 R3-a2）：备份产物旁写 `.meta`（schema/大小/
//! CRC32/SHA-256），恢复前若元数据在位则逐项核对，CRC/摘要不符即拒绝写入设备。

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY};
use crate::manifest::rr3_read_cap;

pub(crate) const RR3_BK_SCHEMA: &str = "rock3.backup.v1";

pub(crate) fn rr3_bk_meta_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".meta");
    PathBuf::from(s)
}

pub(crate) fn rr3_crc_update(mut crc: u32, bs: &[u8]) -> u32 {
    for &b in bs {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let odd = (crc & 1) != 0;
            crc >>= 1;
            if odd {
                crc ^= 0xEDB8_8320;
            }
        }
    }
    crc
}

#[cfg(test)]
pub(crate) fn rr3_crc32(bs: &[u8]) -> u32 {
    !rr3_crc_update(0xFFFF_FFFF, bs)
}

fn rr3_crc_read(f: &mut std::fs::File) -> Result<u32, Rr3Err> {
    let mut buf = vec![0u8; 65_536];
    let mut crc = 0xFFFF_FFFFu32;
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| rr3_err(RR3_INTEGRITY, format!("备份读取失败: {e}"), "检查备份文件"))?;
        if n == 0 {
            return Ok(!crc);
        }
        crc = rr3_crc_update(crc, &buf[..n]);
    }
}

pub(crate) fn rr3_bk_crc_file(f: &mut std::fs::File) -> Result<u32, Rr3Err> {
    f.seek(SeekFrom::Start(0))
        .map_err(|e| rr3_err(RR3_INTEGRITY, format!("备份定位失败: {e}"), "检查备份文件"))
        .and_then(|_| rr3_crc_read(f))
}

pub(crate) fn rr3_bk_meta_write(out: &Path, size: u64, crc: u32, sha: &str) -> Result<(), Rr3Err> {
    let meta = rr3_bk_meta_path(out);
    let text = json!({
        "schema": RR3_BK_SCHEMA, "size": size,
        "crc32": format!("{crc:08x}"), "sha256": sha,
    })
    .to_string();
    let tmp = PathBuf::from(format!("{}.meta.{}.tmp", out.display(), std::process::id()));
    rr_ipc::rr3_atomic_store(&meta, &tmp, text.as_bytes()).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("备份元数据写入失败: {e}"),
            "检查 --out 目录/权限",
        )
    })
}

fn rr3_meta_load(meta: &Path) -> Result<Option<Value>, Rr3Err> {
    if !meta.exists() {
        return Ok(None);
    }
    rr3_read_cap(meta, 4096)
        .map_err(|e| {
            rr3_err(
                RR3_INTEGRITY,
                format!("备份元数据不可读: {e}"),
                "重新生成备份或核对 .meta 文件",
            )
        })
        .and_then(|text| {
            serde_json::from_str::<Value>(&text).map_err(|e| {
                rr3_err(
                    RR3_INTEGRITY,
                    format!("备份元数据形制非法: {e}"),
                    "重新生成备份",
                )
            })
        })
        .and_then(|v| {
            if v.get("schema").and_then(Value::as_str) == Some(RR3_BK_SCHEMA) {
                Ok(Some(v))
            } else {
                Err(rr3_err(
                    RR3_INTEGRITY,
                    "备份元数据 schema 不符",
                    "重新生成备份",
                ))
            }
        })
}

fn rr3_meta_cmp(v: &Value, size: u64, sha: &str, crc: u32) -> Result<(), Rr3Err> {
    let msize = v.get("size").and_then(Value::as_u64);
    let msha = v.get("sha256").and_then(Value::as_str);
    let mcrc = v.get("crc32").and_then(Value::as_str);
    if msize != Some(size) || msha != Some(sha) {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("备份文件与元数据不符: size={size}/{msize:?} sha256={sha}/{msha:?}"),
            "重新备份；残缺或被替换的备份不得用于恢复",
        ));
    }
    let want = format!("{crc:08x}");
    if mcrc != Some(want.as_str()) {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("备份 CRC 不符: 实算 {want} 元数据 {mcrc:?}"),
            "重新备份；CRC 不符的备份不得用于恢复",
        ));
    }
    Ok(())
}

fn rr3_meta_check_crc(
    f: &mut std::fs::File,
    v: &Value,
    size: u64,
    sha: &str,
) -> Result<(), Rr3Err> {
    rr3_bk_crc_file(f).and_then(|crc| {
        f.seek(SeekFrom::Start(0))
            .map_err(|e| rr3_err(RR3_INTEGRITY, format!("备份定位失败: {e}"), "检查备份文件"))
            .and_then(|_| rr3_meta_cmp(v, size, sha, crc))
    })
}

pub(crate) fn rr3_bk_meta_check(
    src: &Path,
    f: &mut std::fs::File,
    size: u64,
    sha: &str,
) -> Result<(), Rr3Err> {
    let meta = rr3_bk_meta_path(src);
    rr3_meta_load(&meta).and_then(|v| match v {
        Some(v) => rr3_meta_check_crc(f, &v, size, sha),
        None => Ok(()),
    })
}

/// 备份应答载荷：块/RK 共用 adapter/设备/路径/长度/摘要/CRC 六元组。
pub(crate) struct Rr3BkReply<'a> {
    pub(crate) adapter: &'a str,
    pub(crate) dev: &'a str,
    pub(crate) target: Option<&'a str>,
    pub(crate) out: &'a str,
    pub(crate) size: u64,
    pub(crate) sha: &'a str,
    pub(crate) crc: u32,
}

impl<'a> Rr3BkReply<'a> {
    /// 构造公共字段；设备目标名（如有）用 [`Self::rr3_with_target`] 追加。
    pub(crate) fn rr3_new(
        adapter: &'a str,
        dev: &'a str,
        out: &'a str,
        size: u64,
        sha: &'a str,
        crc: u32,
    ) -> Self {
        Self {
            adapter,
            dev,
            target: None,
            out,
            size,
            sha,
            crc,
        }
    }

    /// 追加可选的清单目标名（块设备备份带 target，RK 无）。
    pub(crate) fn rr3_with_target(mut self, target: &'a str) -> Self {
        self.target = Some(target);
        self
    }
}

/// 备份应答公共件：JSON 或 PASS 行同源成形。
pub(crate) fn rr3_bk_reply_common(a: &Rr3Args, r: &Rr3BkReply<'_>) -> String {
    if a.has("--json") {
        let mut v = json!({
            "ok": true, "command": "backup", "adapter": r.adapter,
            "device": r.dev, "path": r.out, "size": r.size,
            "sha256": r.sha, "crc32": format!("{:08x}", r.crc),
        });
        if let Some(t) = r.target {
            v["target"] = json!(t);
        }
        v.to_string()
    } else {
        format!(
            "备份 PASS: adapter={} device={} path={} size={} sha256={} crc32={:08x}",
            r.adapter, r.dev, r.out, r.size, r.sha, r.crc
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_known_vector() {
        assert_eq!(rr3_crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(rr3_crc32(b""), 0);
    }
}
