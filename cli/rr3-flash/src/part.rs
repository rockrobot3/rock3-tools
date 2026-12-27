// SPDX-License-Identifier: Apache-2.0
//! ESP32 分区表一致性校验（S43）：清单声明表 SHA-256、整片镜像 0x8000 内嵌表
//! 与 CSV 逐项判等，并把制品写入区间限制在分区边界内，失败零写入。

use std::path::Path;

use toml::Value;

use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY, RR3_MANIFEST};
use crate::manifest::{rr3_open_art, rr3_rel_name_ok, Rr3Artifact, Rr3Manifest};

mod img;
#[cfg(test)]
pub use img::rr3_part_img;

const RR3_PART_MAGIC: u16 = 0xAA50;
const RR3_PART_MD5: u16 = 0xEBEB;
const RR3_PART_OFF: u64 = 0x8000;
const RR3_PART_MAX: usize = 0xC00;

const RR3_SUBS: [(&str, u8); 8] = [
    ("factory", 0),
    ("test", 0x20),
    ("phy", 1),
    ("nvs", 2),
    ("coredump", 3),
    ("nvs_keys", 4),
    ("efuse", 5),
    ("undefined", 6),
];

#[derive(Debug, PartialEq, Eq)]
pub struct Rr3Part {
    pub name: String,
    pub ptype: u8,
    pub subtype: u8,
    pub offset: u64,
    pub size: u64,
}

fn rr3_num(s: &str) -> Option<u64> {
    let t = s.trim();
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"));
    t.parse::<u64>()
        .ok()
        .or_else(|| hex.and_then(|x| u64::from_str_radix(x, 16).ok()))
}

fn rr3_u8(v: Option<u64>) -> Option<u8> {
    v.and_then(|x| u8::try_from(x).ok())
}

fn rr3_ptype(s: &str) -> Result<u8, Rr3Err> {
    let t = s.trim();
    let sym = (t == "app")
        .then_some(0u64)
        .or_else(|| (t == "data").then_some(1));
    rr3_u8(sym.or_else(|| rr3_num(t))).ok_or_else(|| {
        rr3_err(
            RR3_MANIFEST,
            format!("分区表 type 非法: {t}"),
            "检查 partitions.csv 的 type 列",
        )
    })
}

fn rr3_ota_sub(ptype: u8) -> u8 {
    if ptype == 0 {
        0x10
    } else {
        0
    }
}

fn rr3_psub(ptype: u8, s: &str) -> Result<u8, Rr3Err> {
    let t = s.trim();
    let sym = RR3_SUBS.iter().find(|(k, _)| *k == t).map(|(_, v)| *v);
    let ota = (t == "ota").then(|| rr3_ota_sub(ptype));
    ota.or(sym).or_else(|| rr3_u8(rr3_num(t))).ok_or_else(|| {
        rr3_err(
            RR3_MANIFEST,
            format!("分区表 subtype 非法: {t}"),
            "检查 partitions.csv 的 subtype 列",
        )
    })
}

fn rr3_cols(line: &str) -> Vec<&str> {
    line.split(',').map(str::trim).collect()
}

fn rr3_col_ok(f: &[&str]) -> bool {
    f.len() >= 5 && !f[0].is_empty()
}

fn rr3_col_num(f: &[&str], i: usize, ln: usize) -> Result<u64, Rr3Err> {
    rr3_num(f[i]).ok_or_else(|| {
        rr3_err(
            RR3_MANIFEST,
            format!("分区表第 {ln} 行数值非法: {}", f[i]),
            "使用 0x 十六进制或十进制",
        )
    })
}

fn rr3_line_head(f: &[&str]) -> Result<(String, u8, u8), Rr3Err> {
    let ptype = rr3_ptype(f[1])?;
    let subtype = rr3_psub(ptype, f[2])?;
    Ok((f[0].to_string(), ptype, subtype))
}

fn rr3_line_body(f: &[&str], ln: usize) -> Result<(u64, u64), Rr3Err> {
    Ok((rr3_col_num(f, 3, ln)?, rr3_col_num(f, 4, ln)?))
}

fn rr3_part_line(line: &str, ln: usize) -> Result<Rr3Part, Rr3Err> {
    let f = rr3_cols(line);
    if !rr3_col_ok(&f) {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("分区表第 {ln} 行列数不足（需 name,type,subtype,offset,size）"),
            "修正 partitions.csv",
        ));
    }
    let (name, ptype, subtype) = rr3_line_head(&f)?;
    let (offset, size) = rr3_line_body(&f, ln)?;
    if (size == 0) | offset.checked_add(size).is_none() {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!(
                "分区表第 {ln} 行区间非法: {name}@{offset:#x}+{size:#x}（须 size>0 且 offset+size 不溢出）"
            ),
            "修正 partitions.csv",
        ));
    }
    Ok(Rr3Part {
        name,
        ptype,
        subtype,
        offset,
        size,
    })
}

fn rr3_skip(t: &str) -> bool {
    t.is_empty() || t.starts_with('#')
}

fn rr3_csv_done(out: Vec<Rr3Part>) -> Result<Vec<Rr3Part>, Rr3Err> {
    if out.is_empty() {
        return Err(rr3_err(
            RR3_MANIFEST,
            "分区表为空",
            "partitions.csv 至少声明一个分区",
        ));
    }
    Ok(out)
}

pub fn rr3_part_csv(text: &str) -> Result<Vec<Rr3Part>, Rr3Err> {
    let mut out = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let t = line.trim();
        if !rr3_skip(t) {
            out.push(rr3_part_line(t, ln + 1)?);
        }
    }
    rr3_csv_done(out)
}

fn rr3_eq_len(a: usize, b: usize) -> Result<(), Rr3Err> {
    if a == b {
        return Ok(());
    }
    Err(rr3_err(
        RR3_INTEGRITY,
        format!("分区数不一致：镜像 {a} vs 清单 {b}"),
        "整片镜像与 partitions.csv 不同版，重新构建/拉取同版制品",
    ))
}

fn rr3_eq_rows(a: &[Rr3Part], b: &[Rr3Part]) -> Result<(), Rr3Err> {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            return Err(rr3_err(
                RR3_INTEGRITY,
                format!(
                    "分区不一致: 镜像 {}@{:#x}+{:#x} vs 清单 {}@{:#x}+{:#x}",
                    x.name, x.offset, x.size, y.name, y.offset, y.size
                ),
                "整片镜像与 partitions.csv 不同版，重新构建/拉取同版制品",
            ));
        }
    }
    Ok(())
}

pub fn rr3_part_eq(a: &[Rr3Part], b: &[Rr3Part]) -> Result<(), Rr3Err> {
    rr3_eq_len(a.len(), b.len())?;
    rr3_eq_rows(a, b)
}

fn rr3_hex_ch(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

fn rr3_sha_ok(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(rr3_hex_ch)
}

fn rr3_part_vals(m: &Rr3Manifest) -> Option<(String, String)> {
    let p = m.part_path.as_ref()?;
    let s = m.part_sha.as_ref()?;
    Some((p.clone(), s.clone()))
}

/// 清单 `[partition_table]` 段形制门：须为表且 path/sha256 两键齐备字符串
/// （不适用走 path="none" 与全零 sha256 哨兵）；缺/错型点名拒，不得静默当
/// "未声明"跳过覆盖门（app-only 写会绕过分区边界保护）。
pub(crate) fn rr3_part_fields(doc: &Value) -> Result<(Option<String>, Option<String>), Rr3Err> {
    let Some(t) = doc.get("partition_table").and_then(Value::as_table) else {
        let got = doc
            .get("partition_table")
            .map_or("缺".to_string(), |v| v.to_string());
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("清单 [partition_table] 须为表，收到 {got}"),
            "补齐 partition_table 段（不适用写 path=\"none\" 与全零 sha256）",
        ));
    };
    let field = |key: &str| -> Result<String, Rr3Err> {
        let Some(v) = t.get(key) else {
            return Err(rr3_err(
                RR3_MANIFEST,
                format!("清单 [partition_table] 缺 {key}（不适用写 path=\"none\" 与全零 sha256）"),
                "补齐 partition_table 段",
            ));
        };
        v.as_str().map(str::to_string).ok_or_else(|| {
            rr3_err(
                RR3_MANIFEST,
                format!("清单 [partition_table] {key} 须字符串，收到 {v}"),
                "修正 partition_table 段",
            )
        })
    };
    Ok((Some(field("path")?), Some(field("sha256")?)))
}

fn rr3_part_absent(path: &str, sha: &str) -> bool {
    path.is_empty() || path == "none" || sha.bytes().all(|b| b == b'0')
}

/// 分区表单开面（S49-447）：同一 fd 读出字节 → 现算 SHA-256 比对清单 → 同批
/// 字节解析 CSV，不再「先按路径算摘要、再按路径重开读 CSV」（两次打开之间换包
/// 会让摘要与解析对象不同源，边界门失效）。
fn rr3_part_load(p: &Path, sha: &str) -> Result<Vec<Rr3Part>, Rr3Err> {
    use std::io::Read;
    let f = rr3_open_art(p, RR3_INTEGRITY, "分区表", "分区表须随清单同目录存在")?;
    let mut buf = Vec::new();
    f.take(65537).read_to_end(&mut buf).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("分区表不可读: {e}"),
            "确认 partitions.csv 可读",
        )
    })?;
    if buf.len() > 65536 {
        return Err(rr3_err(
            RR3_MANIFEST,
            "分区表超过上限 65536 字节",
            "精简 partitions.csv",
        ));
    }
    let hash: [u8; 32] = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&buf).into()
    };
    let got = rr_ota::sign::rr3_hex_encode(&hash);
    if got != sha {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("分区表 SHA-256 与清单不一致（清单 {sha}，实得 {got}）"),
            "重新拉取与清单同版的分区表",
        ));
    }
    let text = String::from_utf8(buf).map_err(|e| {
        rr3_err(
            RR3_MANIFEST,
            format!("分区表非 UTF-8: {e}"),
            "确认 partitions.csv 为 UTF-8",
        )
    })?;
    rr3_part_csv(&text)
}

fn rr3_part_decl(m: &Rr3Manifest) -> Result<Option<Vec<Rr3Part>>, Rr3Err> {
    let Some((path, sha)) = rr3_part_vals(m) else {
        return Ok(None);
    };
    if rr3_part_absent(&path, &sha) {
        return Ok(None);
    }
    if !rr3_sha_ok(&sha) {
        return Err(rr3_err(
            RR3_MANIFEST,
            "清单 partition_table.sha256 非 64 位小写 hex",
            "重新生成清单",
        ));
    }
    if !rr3_rel_name_ok(&path) {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("清单 partition_table.path 非法（须单一路径分量，无 .. 穿越）: {path:?}"),
            "重新生成清单",
        ));
    }
    let p = m.dir.join(&path);
    rr3_part_load(&p, &sha).map(Some)
}

fn rr3_part_cover(parts: &[Rr3Part], art: &Rr3Artifact) -> Result<(), Rr3Err> {
    let Some(off) = art.offset else {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("制品 {} 缺 offset（无法判定写入分区区间）", art.name),
            "在清单 artifacts 中声明 offset 并重新签名",
        ));
    };
    let Some(end) = off.checked_add(art.size) else {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("制品 {} 写入区间溢出: 0x{off:x}+0x{:x}", art.name, art.size),
            "核对清单 offset/size 与 partitions.csv",
        ));
    };
    let inside = parts
        .iter()
        .any(|p| off >= p.offset && end <= p.offset.saturating_add(p.size));
    if inside {
        return Ok(());
    }
    Err(rr3_err(
        RR3_INTEGRITY,
        format!(
            "制品 {} 写入区间 0x{off:x}+0x{:x} 未落在任何分区内",
            art.name, art.size
        ),
        "核对清单 offset 与 partitions.csv",
    ))
}

fn rr3_part_full(
    m: &Rr3Manifest,
    art: &Rr3Artifact,
    csv: Option<&Vec<Rr3Part>>,
) -> Result<(), Rr3Err> {
    let p = m.dir.join(&art.path);
    let mut f = rr3_open_art(&p, RR3_INTEGRITY, "整片镜像", "确认制品路径可读")?;
    crate::verify::rr3_art_match(&mut f, art, "整片镜像")?;
    let tab = img::rr3_part_img_fd(&mut f)?;
    let Some(want) = csv else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "整片镜像清单未声明 partition_table（需 path 与 sha256）",
            "生成清单时传 --partition-table 并完成签名",
        ));
    };
    rr3_part_eq(&tab, want)
}

fn rr3_part_apps(m: &Rr3Manifest, csv: Option<&Vec<Rr3Part>>) -> Result<(), Rr3Err> {
    let Some(parts) = csv else {
        return Ok(());
    };
    for art in &m.artifacts {
        if art.kind != "merged" {
            rr3_part_cover(parts, art)?;
        }
    }
    Ok(())
}

pub fn rr3_esp_part_check(m: &Rr3Manifest, mode: &str) -> Result<(), Rr3Err> {
    if mode == "erase" {
        return Ok(());
    }
    let csv = rr3_part_decl(m)?;
    let merged = m.artifacts.iter().find(|a| a.kind == "merged");
    match (mode, merged) {
        ("full", Some(art)) => rr3_part_full(m, art, csv.as_ref()),
        _ => rr3_part_apps(m, csv.as_ref()),
    }
}

#[cfg(test)]
mod tests;
