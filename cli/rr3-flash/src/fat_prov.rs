// SPDX-License-Identifier: Apache-2.0
//! FAT 供给文件写读共用件（0.0.8 R3-a2）：整文件 vfat / MBR FAT 分区注入与
//! 回读比对、BPB 声明容量门，供镜像注入与设备供给复用。

use std::io::{Read, Seek, SeekFrom, Write};

use crate::err::{rr3_err, Rr3Err, RR3_FLASH};

pub(crate) const RR3_PROV_VFAT: &str = "rr3-provision.toml";

pub(crate) fn rr3_fat_err(msg: impl Into<String>) -> Rr3Err {
    rr3_err(RR3_FLASH, msg, "检查镜像/设备路径、分区类型与空间")
}

pub(crate) fn rr3_fat_write<T: fatfs::ReadWriteSeek>(disk: T, doc: &[u8]) -> Result<(), Rr3Err> {
    fatfs::FileSystem::new(disk, fatfs::FsOptions::new())
        .map_err(|e| rr3_fat_err(format!("vfat 解析失败: {e}")))
        .and_then(|fs| {
            fs.root_dir()
                .create_file(RR3_PROV_VFAT)
                .map_err(|e| rr3_fat_err(format!("vfat 建文件失败: {e}")))
                .and_then(|mut f| {
                    f.truncate()
                        .map_err(|e| rr3_fat_err(format!("vfat 写入失败: {e}")))
                        .and_then(|_| {
                            f.write_all(doc)
                                .map_err(|e| rr3_fat_err(format!("vfat 写入失败: {e}")))
                        })
                        .and_then(|_| {
                            f.flush()
                                .map_err(|e| rr3_fat_err(format!("vfat 写入失败: {e}")))
                        })
                })
        })
}

pub(crate) fn rr3_fat_read<T: fatfs::ReadWriteSeek>(disk: T) -> Result<Vec<u8>, Rr3Err> {
    fatfs::FileSystem::new(disk, fatfs::FsOptions::new())
        .map_err(|e| rr3_fat_err(format!("vfat 回读解析失败: {e}")))
        .and_then(|fs| {
            fs.root_dir()
                .open_file(RR3_PROV_VFAT)
                .map_err(|e| rr3_fat_err(format!("vfat 回读打开失败: {e}")))
                .and_then(|mut f| {
                    let mut out = Vec::new();
                    f.read_to_end(&mut out)
                        .map_err(|e| rr3_fat_err(format!("vfat 回读失败: {e}")))
                        .map(|_| out)
                })
        })
}

pub(crate) fn rr3_fat_cmp(back: Vec<u8>, doc: &[u8]) -> Result<(), Rr3Err> {
    (back == doc)
        .then_some(())
        .ok_or_else(|| rr3_fat_err("供给分区回读不一致"))
}

pub(crate) fn rr3_fat_bpb_need(f: &mut std::fs::File) -> std::io::Result<u64> {
    let mut b = [0u8; 64];
    f.seek(SeekFrom::Start(0))
        .and_then(|_| f.read_exact(&mut b))
        .map(|_| {
            let bps = u16::from_le_bytes([b[11], b[12]]) as u64;
            let t16 = u16::from_le_bytes([b[19], b[20]]) as u64;
            let tot = if t16 != 0 {
                t16
            } else {
                u32::from_le_bytes([b[32], b[33], b[34], b[35]]) as u64
            };
            bps.saturating_mul(tot)
        })
}

pub(crate) fn rr3_fat_mbr(f: &mut std::fs::File) -> Option<(u64, u64)> {
    let mut mbr = [0u8; 512];
    f.seek(SeekFrom::Start(0))
        .and_then(|_| f.read_exact(&mut mbr))
        .ok()
        .and_then(|_| {
            if (mbr[510] != 0x55) | (mbr[511] != 0xAA) {
                return None;
            }
            (0..4).map(|i| 446 + i * 16).find_map(|o| {
                let fat = [0x01u8, 0x04, 0x06, 0x0B, 0x0C, 0x0E].contains(&mbr[o + 4]);
                let start = u32::from_le_bytes([mbr[o + 8], mbr[o + 9], mbr[o + 10], mbr[o + 11]]);
                let secs = u32::from_le_bytes([mbr[o + 12], mbr[o + 13], mbr[o + 14], mbr[o + 15]]);
                (fat & (start > 0) & (secs > 0)).then_some((start as u64 * 512, secs as u64 * 512))
            })
        })
}

/// 镜像/设备内区间窗口：读写限定在 `[base, base+len)`，越界拒且不扩展文件。
pub(crate) struct Rr3Slice {
    f: std::fs::File,
    base: u64,
    len: u64,
    pos: u64,
}

impl Rr3Slice {
    pub(crate) fn of(mut f: std::fs::File, base: u64, len: u64) -> std::io::Result<Self> {
        f.seek(SeekFrom::End(0)).and_then(|flen| {
            if base.checked_add(len).is_none_or(|end| end > flen) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("区间 [{base}, +{len}) 超出镜像长度 {flen}（镜像截断或分区表损坏）"),
                ));
            }
            f.seek(SeekFrom::Start(0)).map(|_| Self {
                f,
                base,
                len,
                pos: 0,
            })
        })
    }

    #[cfg(test)]
    pub(crate) fn new(img: &std::path::Path, base: u64, len: u64) -> std::io::Result<Self> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(img)
            .and_then(|f| Self::of(f, base, len))
    }
}

impl Read for Rr3Slice {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let n = buf.len().min((self.len - self.pos) as usize);
        let pos = self.base + self.pos;
        let got = self
            .f
            .seek(SeekFrom::Start(pos))
            .and_then(|_| self.f.read(&mut buf[..n]));
        got.inspect(|g| self.pos += *g as u64)
    }
}

impl Write for Rr3Slice {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.pos >= self.len {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        let n = buf.len().min((self.len - self.pos) as usize);
        let pos = self.base + self.pos;
        let put = self
            .f
            .seek(SeekFrom::Start(pos))
            .and_then(|_| self.f.write(&buf[..n]));
        put.inspect(|p| self.pos += *p as u64)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.f.flush()
    }
}

impl Seek for Rr3Slice {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let next = match from {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
            SeekFrom::End(o) => self.len as i128 + o as i128,
        };
        if (next < 0) | (next > self.len as i128) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}
