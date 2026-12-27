// SPDX-License-Identifier: Apache-2.0
//! Pi 工厂镜像供给分区注入（N-16②）：消费 provision TOML → 白名单校验 → 写分区 →
//! 回读比对。ext4 分区用 debugfs（无需特权）；vfat 引导分区用 fatfs 库内写入。

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_TARGET, RR3_USAGE};
use crate::prov;
use crate::targets::{rr3_target_find, Rr3Target};

const RR3_PROV_DEST: &str = "/boot/firmware/rr3-provision.toml";
const RR3_PROV_VFAT: &str = "rr3-provision.toml";

fn rr3_img_err(msg: impl Into<String>) -> Rr3Err {
    rr3_err(RR3_FLASH, msg, "检查镜像路径/分区类型与 debugfs 工具")
}

fn rr3_img_pi(t: Rr3Target) -> Result<Rr3Target, Rr3Err> {
    (t.id == "pi4b")
        .then_some(t)
        .ok_or_else(|| rr3_err(RR3_TARGET, "工厂镜像供给注入仅支持 pi4b", "检查 --target"))
}

fn rr3_img_ext4(img: &Path) -> bool {
    let Ok(mut f) = File::open(img) else {
        return false;
    };
    let mut magic = [0u8; 2];
    f.seek(SeekFrom::Start(1080)).is_ok()
        & f.read_exact(&mut magic).is_ok()
        & (u16::from_le_bytes(magic) == 0xEF53)
}

fn rr3_img_dbg(img: &Path, req: &str) -> Result<Output, Rr3Err> {
    Command::new("debugfs")
        .arg("-w")
        .arg("-R")
        .arg(req)
        .arg(img)
        .output()
        .map_err(|e| rr3_img_err(format!("debugfs 不可用: {e}")))
}

fn rr3_img_dbg_ok(img: &Path, req: &str) -> Result<(), Rr3Err> {
    let out = rr3_img_dbg(img, req)?;
    out.status.success().then_some(()).ok_or_else(|| {
        rr3_img_err(format!(
            "debugfs 失败: {req}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    })
}

fn rr3_img_tmp(doc: &[u8]) -> Result<PathBuf, Rr3Err> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("rr3-prov-{}-{nanos}.toml", std::process::id()));
    let mut opt = OpenOptions::new();
    opt.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.mode(0o600);
    }
    opt.open(&path)
        .and_then(|mut f| f.write_all(doc).and_then(|_| f.sync_all()))
        .map(|_| path.clone())
        .map_err(|e| {
            let _ = fs::remove_file(&path);
            rr3_img_err(format!("临时供给写入失败: {e}"))
        })
}

fn rr3_img_sync(img: &Path) -> Result<(), Rr3Err> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(img)
        .and_then(|f| f.sync_all())
        .map_err(|e| rr3_img_err(format!("镜像 fsync 失败: {e}")))
}

fn rr3_img_file(img: &Path) -> Result<&Path, Rr3Err> {
    crate::manifest::rr3_open_art(
        img,
        RR3_FLASH,
        "镜像",
        "检查 --image 路径（须普通文件，符号链接拒）",
    )
    .map(|_| img)
}

fn rr3_img_ext4_inject(img: &Path, doc: &[u8]) -> Result<(), Rr3Err> {
    let tmp = rr3_img_tmp(doc)?;
    let _ = rr3_img_dbg(img, "mkdir /boot");
    let _ = rr3_img_dbg(img, "mkdir /boot/firmware");
    let _ = rr3_img_dbg(img, &format!("rm {RR3_PROV_DEST}"));
    let rc = rr3_img_dbg_ok(img, &format!("write {} {RR3_PROV_DEST}", tmp.display()));
    let _ = fs::remove_file(&tmp);
    rc?;
    rr3_img_sync(img)?;
    let out = rr3_img_dbg(img, &format!("cat {RR3_PROV_DEST}"))?;
    (out.status.success() & (out.stdout == doc))
        .then_some(())
        .ok_or_else(|| rr3_img_err("供给分区回读不一致"))
}

struct Rr3Slice {
    f: File,
    base: u64,
    len: u64,
    pos: u64,
}

impl Rr3Slice {
    fn new(img: &Path, base: u64, len: u64) -> std::io::Result<Self> {
        let f = OpenOptions::new().read(true).write(true).open(img)?;
        let flen = f.metadata()?.len();
        if base.checked_add(len).is_none_or(|end| end > flen) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("区间 [{base}, +{len}) 超出镜像长度 {flen}（镜像截断或分区表损坏）"),
            ));
        }
        Ok(Self {
            f,
            base,
            len,
            pos: 0,
        })
    }
}

impl Read for Rr3Slice {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let n = buf.len().min((self.len - self.pos) as usize);
        self.f.seek(SeekFrom::Start(self.base + self.pos))?;
        let got = self.f.read(&mut buf[..n])?;
        self.pos += got as u64;
        Ok(got)
    }
}

impl Write for Rr3Slice {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.pos >= self.len {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        let n = buf.len().min((self.len - self.pos) as usize);
        self.f.seek(SeekFrom::Start(self.base + self.pos))?;
        let put = self.f.write(&buf[..n])?;
        self.pos += put as u64;
        Ok(put)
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
        if next < 0 || next > self.len as i128 {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

fn rr3_img_fat_write<T: fatfs::ReadWriteSeek>(disk: T, doc: &[u8]) -> Result<(), Rr3Err> {
    let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new())
        .map_err(|e| rr3_img_err(format!("vfat 镜像解析失败: {e}")))?;
    let mut f = fs
        .root_dir()
        .create_file(RR3_PROV_VFAT)
        .map_err(|e| rr3_img_err(format!("vfat 建文件失败: {e}")))?;
    f.truncate()
        .and_then(|_| f.write_all(doc))
        .and_then(|_| f.flush())
        .map_err(|e| rr3_img_err(format!("vfat 写入失败: {e}")))
}

fn rr3_img_fat_read<T: fatfs::ReadWriteSeek>(disk: T) -> Result<Vec<u8>, Rr3Err> {
    let fs = fatfs::FileSystem::new(disk, fatfs::FsOptions::new())
        .map_err(|e| rr3_img_err(format!("vfat 镜像解析失败: {e}")))?;
    let mut f = fs
        .root_dir()
        .open_file(RR3_PROV_VFAT)
        .map_err(|e| rr3_img_err(format!("vfat 回读打开文件失败: {e}")))?;
    let mut out = Vec::new();
    f.read_to_end(&mut out)
        .map_err(|e| rr3_img_err(format!("vfat 回读失败: {e}")))?;
    Ok(out)
}

fn rr3_img_cmp(back: Vec<u8>, doc: &[u8]) -> Result<(), Rr3Err> {
    (back == doc)
        .then_some(())
        .ok_or_else(|| rr3_img_err("供给分区回读不一致"))
}

/// vfat BPB 声明容量（字节）：整文件 vfat 镜像截断而 BPB 仍称完整时，写入落在
/// 文件内会假 PASS；须先核对声明容量不超实际文件长度（S49-425）。
fn rr3_img_bpb_need(f: &mut File) -> std::io::Result<u64> {
    let mut b = [0u8; 64];
    f.seek(SeekFrom::Start(0))?;
    f.read_exact(&mut b)?;
    let bps = u16::from_le_bytes([b[11], b[12]]) as u64;
    let t16 = u16::from_le_bytes([b[19], b[20]]) as u64;
    let tot = if t16 != 0 {
        t16
    } else {
        u32::from_le_bytes([b[32], b[33], b[34], b[35]]) as u64
    };
    Ok(bps.saturating_mul(tot))
}

fn rr3_img_vfat(img: &Path, doc: &[u8]) -> Result<(), Rr3Err> {
    let len = fs::metadata(img)
        .map_err(|e| rr3_img_err(format!("vfat 镜像元数据失败: {e}")))?
        .len();
    let mut probe = File::open(img).map_err(|e| rr3_img_err(format!("vfat 镜像打开失败: {e}")))?;
    let need = rr3_img_bpb_need(&mut probe)
        .map_err(|e| rr3_img_err(format!("vfat 镜像 BPB 读取失败: {e}")))?;
    if need > len {
        return Err(rr3_img_err(format!(
            "vfat 镜像截断（BPB 声明 {need}B > 实际 {len}B）"
        )));
    }
    let slice =
        Rr3Slice::new(img, 0, len).map_err(|e| rr3_img_err(format!("vfat 镜像打开失败: {e}")))?;
    rr3_img_fat_write(slice, doc)
        .and_then(|_| rr3_img_sync(img))
        .and_then(|_| File::open(img).map_err(|e| rr3_img_err(format!("vfat 回读打开失败: {e}"))))
        .and_then(rr3_img_fat_read)
        .and_then(|back| rr3_img_cmp(back, doc))
}

fn rr3_img_mbr_fat(img: &Path) -> Option<(u64, u64)> {
    let mut f = File::open(img).ok()?;
    let mut mbr = [0u8; 512];
    f.read_exact(&mut mbr).ok()?;
    if (mbr[510] != 0x55) | (mbr[511] != 0xAA) {
        return None;
    }
    (0..4).map(|i| 446 + i * 16).find_map(|o| {
        let fat = [0x01u8, 0x04, 0x06, 0x0B, 0x0C, 0x0E].contains(&mbr[o + 4]);
        let start = u32::from_le_bytes([mbr[o + 8], mbr[o + 9], mbr[o + 10], mbr[o + 11]]);
        let secs = u32::from_le_bytes([mbr[o + 12], mbr[o + 13], mbr[o + 14], mbr[o + 15]]);
        (fat & (start > 0) & (secs > 0)).then_some((start as u64 * 512, secs as u64 * 512))
    })
}

fn rr3_img_vfat_slice(img: &Path, off: u64, size: u64, doc: &[u8]) -> Result<(), Rr3Err> {
    let slice = Rr3Slice::new(img, off, size)
        .map_err(|e| rr3_img_err(format!("vfat 分区打开失败: {e}")))?;
    rr3_img_fat_write(slice, doc)
        .and_then(|_| rr3_img_sync(img))
        .and_then(|_| {
            Rr3Slice::new(img, off, size)
                .map_err(|e| rr3_img_err(format!("vfat 分区回读打开失败: {e}")))
        })
        .and_then(rr3_img_fat_read)
        .and_then(|back| rr3_img_cmp(back, doc))
}

fn rr3_img_reply(a: &Rr3Args, fs: &str, dest: &str, bytes: usize, image: &str) -> String {
    let text =
        format!("供给分区注入 PASS: image={image} fs={fs} path={dest} bytes={bytes} 回读一致");
    let js = json!({
        "ok": true, "command": "provision-image", "image": image, "fs": fs,
        "partition_path": dest, "bytes": bytes, "partition_injected": true, "readback": true,
    })
    .to_string();
    [text, js][usize::from(a.has("--json"))].clone()
}

fn rr3_img_doc(a: &Rr3Args) -> Result<String, Rr3Err> {
    a.req("--from")
        .and_then(|src| {
            crate::manifest::rr3_read_cap(Path::new(src), 4096).map_err(|e| {
                rr3_err(
                    RR3_USAGE,
                    format!("供给文件不可读: {e}"),
                    "先运行 rr3-flash provision 生成",
                )
            })
        })
        .and_then(|doc| prov::rr3_prov_check_text(&doc).map(|_| doc))
}

fn rr3_img_apply(a: &Rr3Args, img: &str, path: &Path, doc: &str) -> Result<String, Rr3Err> {
    if rr3_img_ext4(path) {
        rr3_img_ext4_inject(path, doc.as_bytes())?;
        return Ok(rr3_img_reply(a, "ext4", RR3_PROV_DEST, doc.len(), img));
    }
    if let Some((off, size)) = rr3_img_mbr_fat(path) {
        rr3_img_vfat_slice(path, off, size, doc.as_bytes())?;
        return Ok(rr3_img_reply(a, "vfat-mbr", RR3_PROV_VFAT, doc.len(), img));
    }
    rr3_img_vfat(path, doc.as_bytes())?;
    Ok(rr3_img_reply(a, "vfat", RR3_PROV_VFAT, doc.len(), img))
}

pub fn rr3_cmd_prov_img(a: &Rr3Args) -> Result<String, Rr3Err> {
    a.req("--target")
        .and_then(rr3_target_find)
        .and_then(rr3_img_pi)
        .and_then(|_| a.req("--image"))
        .and_then(|img| rr3_img_file(Path::new(img)).map(|p| (img, p)))
        .and_then(|(img, p)| rr3_img_doc(a).map(|doc| (img, p, doc)))
        .and_then(|(img, p, doc)| rr3_img_apply(a, img, p, &doc))
}

#[cfg(test)]
mod tests;
