// SPDX-License-Identifier: Apache-2.0
//! 设备 boot FAT 供给写入（0.0.8 R3-a2）：pi4b/rk3566/k1/k3 的供给配置
//! 直接写入设备 boot FAT（整文件 vfat 或 MBR FAT 分区），fsync 后回读逐字节比对。

use std::io::{Seek, SeekFrom};
use std::path::Path;

use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET};
use crate::fat_prov::{
    rr3_fat_bpb_need, rr3_fat_cmp, rr3_fat_mbr, rr3_fat_read, rr3_fat_write, Rr3Slice,
};

pub(crate) const RR3_PROV_VFAT: &str = crate::fat_prov::RR3_PROV_VFAT;

fn rr3_dev_kind_ok(md: &std::fs::Metadata, dev: &Path) -> Result<(), Rr3Err> {
    let ft = md.file_type();
    let ok = ft.is_file() || {
        #[cfg(unix)]
        {
            std::os::unix::fs::FileTypeExt::is_block_device(&ft)
        }
        #[cfg(not(unix))]
        {
            false
        }
    };
    if ok {
        return Ok(());
    }
    Err(rr3_err(
        RR3_TARGET,
        format!("供给设备 {} 不是普通文件/块设备，拒写", dev.display()),
        "检查 --device",
    ))
}

fn rr3_dev_open(dev: &Path) -> Result<(std::fs::File, u64), Rr3Err> {
    let mut opt = std::fs::OpenOptions::new();
    opt.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW);
    }
    opt.open(dev)
        .map_err(|e| {
            rr3_err(
                RR3_TARGET,
                format!(
                    "供给设备 {} 打开失败（不存在/符号链接/无权限均拒）: {e}",
                    dev.display()
                ),
                "检查 --device 路径与读写权限",
            )
        })
        .and_then(|mut f| {
            f.metadata()
                .map_err(|e| rr3_err(RR3_TARGET, format!("供给设备元数据失败: {e}"), "检查设备"))
                .and_then(|md| rr3_dev_kind_ok(&md, dev).map(|_| md))
                .and_then(|_| {
                    f.seek(SeekFrom::End(0))
                        .map_err(|e| {
                            rr3_err(RR3_TARGET, format!("供给设备容量读取失败: {e}"), "检查设备")
                        })
                        .and_then(|len| {
                            f.seek(SeekFrom::Start(0))
                                .map_err(|e| {
                                    rr3_err(
                                        RR3_TARGET,
                                        format!("供给设备定位失败: {e}"),
                                        "检查设备",
                                    )
                                })
                                .map(|_| (f, len))
                        })
                })
        })
}

fn rr3_dev_verify(f: &mut std::fs::File, base: u64, len: u64, doc: &[u8]) -> Result<(), Rr3Err> {
    f.sync_all()
        .map_err(|e| rr3_err(RR3_FLASH, format!("供给设备刷盘失败: {e}"), "检查设备连接"))
        .and_then(|_| {
            f.try_clone()
                .map_err(|e| rr3_err(RR3_FLASH, format!("供给设备回读句柄失败: {e}"), "检查设备"))
                .and_then(|fd| {
                    Rr3Slice::of(fd, base, len).map_err(|e| {
                        rr3_err(
                            RR3_FLASH,
                            format!("供给设备回读窗口失败: {e}"),
                            "检查设备容量",
                        )
                    })
                })
                .and_then(rr3_fat_read)
                .and_then(|back| rr3_fat_cmp(back, doc))
        })
}

fn rr3_dev_mbr(f: &mut std::fs::File, off: u64, size: u64, doc: &[u8]) -> Result<(), Rr3Err> {
    f.try_clone()
        .map_err(|e| rr3_err(RR3_FLASH, format!("供给分区句柄失败: {e}"), "检查设备"))
        .and_then(|fd| {
            Rr3Slice::of(fd, off, size)
                .map_err(|e| rr3_err(RR3_FLASH, format!("供给分区越界: {e}"), "检查设备分区表"))
        })
        .and_then(|slice| rr3_fat_write(slice, doc))
        .and_then(|_| rr3_dev_verify(f, off, size, doc))
}

fn rr3_dev_bpb(f: &mut std::fs::File, len: u64) -> Result<(), Rr3Err> {
    rr3_fat_bpb_need(f)
        .map_err(|e| {
            rr3_err(
                RR3_FLASH,
                format!("vfat 设备 BPB 读取失败: {e}"),
                "检查设备",
            )
        })
        .and_then(|need| {
            if need > len {
                return Err(rr3_err(
                    RR3_FLASH,
                    format!("vfat 设备截断（BPB 声明 {need}B > 实际 {len}B）"),
                    "检查设备容量/分区",
                ));
            }
            Ok(())
        })
}

fn rr3_dev_vfat(f: &mut std::fs::File, len: u64, doc: &[u8]) -> Result<(), Rr3Err> {
    f.try_clone()
        .map_err(|e| rr3_err(RR3_FLASH, format!("供给设备句柄失败: {e}"), "检查设备"))
        .and_then(|fd| {
            Rr3Slice::of(fd, 0, len)
                .map_err(|e| rr3_err(RR3_FLASH, format!("供给设备窗口失败: {e}"), "检查设备"))
        })
        .and_then(|slice| rr3_fat_write(slice, doc))
        .and_then(|_| rr3_dev_verify(f, 0, len, doc))
}

fn rr3_dev_inject(f: &mut std::fs::File, len: u64, doc: &[u8]) -> Result<(String, String), Rr3Err> {
    if let Some((off, size)) = rr3_fat_mbr(f) {
        return rr3_dev_mbr(f, off, size, doc)
            .map(|_| ("vfat-mbr".to_string(), RR3_PROV_VFAT.to_string()));
    }
    rr3_dev_bpb(f, len)
        .and_then(|_| rr3_dev_vfat(f, len, doc))
        .map(|_| ("vfat".to_string(), RR3_PROV_VFAT.to_string()))
}

/// 写设备 boot FAT 并回读一致，返回 `(fs, 分区路径)`。
pub(crate) fn rr3_prov_dev_inject(dev: &str, doc: &[u8]) -> Result<(String, String), Rr3Err> {
    rr3_dev_open(Path::new(dev)).and_then(|(mut f, len)| rr3_dev_inject(&mut f, len, doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_mismatch_rejected() {
        let e = rr3_fat_cmp(b"sn = \"A\"\n".to_vec(), b"sn = \"B\"\n").unwrap_err();
        assert_eq!(e.code, RR3_FLASH);
        assert!(e.msg.contains("回读不一致"), "{}", e.msg);
    }
}
