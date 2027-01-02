// SPDX-License-Identifier: Apache-2.0
//! ESP32 分区表一致性校验测试（S43）：正例 + 偏移漂移/表 SHA/越界/缺表负例。

use std::path::Path;

use super::*;
use crate::err::{RR3_INTEGRITY, RR3_MANIFEST};
use crate::tests::rr3_tmp;

const CSV: &str = "# rr3 layout\n\
nvs,      data, nvs,       0x9000,   0x6000,\n\
phy_init, data, phy,       0xf000,   0x1000,\n\
factory,  app,  factory,   0x10000,  0x2F0000,\n\
spool,    data, undefined, 0x300000, 0x100000,\n";

fn rr3_row(name: &str, t: u8, st: u8, off: u32, sz: u32) -> [u8; 32] {
    let mut b = [0u8; 32];
    b[..2].copy_from_slice(&RR3_PART_MAGIC.to_le_bytes());
    b[2] = t;
    b[3] = st;
    b[4..8].copy_from_slice(&off.to_le_bytes());
    b[8..12].copy_from_slice(&sz.to_le_bytes());
    b[12..12 + name.len()].copy_from_slice(name.as_bytes());
    b
}

fn rr3_table(rows: &[[u8; 32]]) -> Vec<u8> {
    let mut out = vec![0u8; RR3_PART_OFF as usize];
    for r in rows {
        out.extend_from_slice(r);
    }
    let mut end = [0u8; 32];
    end[..2].copy_from_slice(&RR3_PART_MD5.to_le_bytes());
    out.extend_from_slice(&end);
    out
}

fn rr3_std_rows() -> Vec<[u8; 32]> {
    vec![
        rr3_row("nvs", 1, 2, 0x9000, 0x6000),
        rr3_row("phy_init", 1, 1, 0xf000, 0x1000),
        rr3_row("factory", 0, 0, 0x10000, 0x2F0000),
        rr3_row("spool", 1, 6, 0x300000, 0x100000),
    ]
}

fn rr3_art(name: &str, kind: &str, size: u64, offset: Option<u64>) -> Rr3Artifact {
    Rr3Artifact {
        name: name.to_string(),
        kind: kind.to_string(),
        path: name.to_string(),
        sha256: "0".repeat(64),
        size,
        offset,
    }
}

fn rr3_merged(dir: &Path, file: &str, offset: Option<u64>) -> Rr3Artifact {
    let (h, s) = rr_ota::sign::rr3_image_digest(&dir.join(file)).unwrap();
    let mut a = rr3_art(file, "merged", s, offset);
    a.sha256 = rr_ota::sign::rr3_hex_encode(&h);
    a
}

fn rr3_man(dir: &Path, arts: Vec<Rr3Artifact>, pp: Option<&str>, ps: Option<&str>) -> Rr3Manifest {
    Rr3Manifest {
        raw: String::new(),
        dir: dir.to_path_buf(),
        target: "esp32-s3".to_string(),
        version: "0.0.8".to_string(),
        artifacts: arts,
        part_path: pp.map(str::to_string),
        part_sha: ps.map(str::to_string),
        algorithm: "ed25519".to_string(),
        key_id: "0".repeat(16),
        signature: String::new(),
    }
}

fn rr3_csv_sha(dir: &Path) -> String {
    let p = dir.join("partitions.csv");
    std::fs::write(&p, CSV).unwrap();
    let (h, _) = rr_ota::sign::rr3_image_digest(&p).unwrap();
    rr_ota::sign::rr3_hex_encode(&h)
}

/// 分区表路径形制门：清单分区表路径带 `..` 穿越即拒（不 join 出目录读文件）。
#[test]
fn part_missing_md5_rej() {
    let dir = rr3_tmp("partnomd5");
    let rows: Vec<[u8; 32]> = (0..96)
        .map(|i| rr3_row("p", 1, 6, 0x9000 + i * 0x1000, 0x1000))
        .collect();
    let mut img = vec![0u8; RR3_PART_OFF as usize];
    for r in &rows {
        img.extend_from_slice(r);
    }
    let path = dir.join("merged.bin");
    std::fs::write(&path, &img).unwrap();
    let e = rr3_part_img(&path).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("MD5 终止"), "{}", e.msg);
}

#[test]
fn part_csv_range_overflow_rej() {
    let bad = "p, data, nvs, 0x9000, 0xffffffffffffffff,\n";
    let e = rr3_part_csv(bad).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("区间非法"), "{}", e.msg);
    let zero = "p, data, nvs, 0x9000, 0,\n";
    assert_eq!(rr3_part_csv(zero).unwrap_err().code, RR3_MANIFEST);
}

#[test]
fn part_path_traversal_rej() {
    let dir = rr3_tmp("partpath");
    let sha = "a".repeat(64);
    let m = rr3_man(
        &dir,
        vec![rr3_art("merged.bin", "merged", 0x9000, Some(0))],
        Some("../escape.csv"),
        Some(&sha),
    );
    let e = rr3_part_decl(&m).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("partition_table.path"), "{e:?}");
}

/// 分区表单开面（S49-447）：摘要不符点名实得值、超限拒、符号链接拒。
#[test]
fn part_load_single_open() {
    let dir = rr3_tmp("partload");
    let sha = rr3_csv_sha(&dir);
    let bad = "1".repeat(64);
    let arts = || vec![rr3_art("merged.bin", "merged", 0x9000, Some(0))];
    let m = rr3_man(&dir, arts(), Some("partitions.csv"), Some(&bad));
    let e = rr3_part_decl(&m).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("实得") && e.msg.contains(&sha), "{}", e.msg);
    let m = rr3_man(&dir, arts(), Some("partitions.csv"), Some(&sha));
    let rows = rr3_part_decl(&m).unwrap().unwrap();
    assert_eq!(rows.len(), 4);
    let p = dir.join("partitions.csv");
    std::fs::write(&p, "a".repeat(70000)).unwrap();
    let (h, _) = rr_ota::sign::rr3_image_digest(&p).unwrap();
    let big = rr_ota::sign::rr3_hex_encode(&h);
    let m = rr3_man(&dir, arts(), Some("partitions.csv"), Some(&big));
    let e = rr3_part_decl(&m).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("超过上限"), "{}", e.msg);
    #[cfg(unix)]
    {
        std::fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink(dir.join("real.csv"), &p).unwrap();
        let m = rr3_man(&dir, arts(), Some("partitions.csv"), Some(&sha));
        let e = rr3_part_decl(&m).unwrap_err();
        assert_eq!(e.code, RR3_INTEGRITY);
        assert!(e.msg.contains("分区表"), "{}", e.msg);
    }
}

#[test]
fn csv_image_match() {
    let dir = rr3_tmp("part-ok");
    let sha = rr3_csv_sha(&dir);
    std::fs::write(dir.join("merged.bin"), rr3_table(&rr3_std_rows())).unwrap();
    let m = rr3_man(
        &dir,
        vec![rr3_merged(&dir, "merged.bin", Some(0))],
        Some("partitions.csv"),
        Some(&sha),
    );
    rr3_esp_part_check(&m, "full").unwrap();
    let rows = rr3_part_img(&dir.join("merged.bin")).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[2].name, "factory");
    assert_eq!(rows[2].offset, 0x10000);
}

/// 整片镜像同 fd 摘要绑定（S49-449）：清单验过后换包，即使 0x8000 分区表
/// 未变也须在分区表读取前点名拒（旧实现只读 0x8000 表、不核摘要）。
#[test]
fn part_full_tamper_rej() {
    let dir = rr3_tmp("part-tamper");
    let sha = rr3_csv_sha(&dir);
    let img = dir.join("merged.bin");
    std::fs::write(&img, rr3_table(&rr3_std_rows())).unwrap();
    let m = rr3_man(
        &dir,
        vec![rr3_merged(&dir, "merged.bin", Some(0))],
        Some("partitions.csv"),
        Some(&sha),
    );
    rr3_esp_part_check(&m, "full").unwrap();
    let mut bytes = std::fs::read(&img).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(&img, &bytes).unwrap();
    let e = rr3_esp_part_check(&m, "full").unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("校验失败"), "{}", e.msg);
}

#[test]
fn image_drift_rej() {
    let dir = rr3_tmp("part-drift");
    let sha = rr3_csv_sha(&dir);
    let mut rows = rr3_std_rows();
    rows[2] = rr3_row("factory", 0, 0, 0x20000, 0x2F0000);
    std::fs::write(dir.join("merged.bin"), rr3_table(&rows)).unwrap();
    let m = rr3_man(
        &dir,
        vec![rr3_merged(&dir, "merged.bin", Some(0))],
        Some("partitions.csv"),
        Some(&sha),
    );
    let e = rr3_esp_part_check(&m, "full").unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
}

#[test]
fn csv_sha_rej() {
    let dir = rr3_tmp("part-sha");
    let _ = rr3_csv_sha(&dir);
    std::fs::write(dir.join("merged.bin"), rr3_table(&rr3_std_rows())).unwrap();
    let m = rr3_man(
        &dir,
        vec![rr3_merged(&dir, "merged.bin", Some(0))],
        Some("partitions.csv"),
        Some(&"a".repeat(64)),
    );
    assert_eq!(
        rr3_esp_part_check(&m, "full").unwrap_err().code,
        RR3_INTEGRITY
    );
}

#[test]
fn app_outside_rej() {
    let dir = rr3_tmp("part-cover");
    let sha = rr3_csv_sha(&dir);
    let m = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, Some(0x500000))],
        Some("partitions.csv"),
        Some(&sha),
    );
    assert_eq!(
        rr3_esp_part_check(&m, "app-only").unwrap_err().code,
        RR3_INTEGRITY
    );
}

#[test]
fn app_missing_offset_rej() {
    let dir = rr3_tmp("part-noff");
    let sha = rr3_csv_sha(&dir);
    let m = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, None)],
        Some("partitions.csv"),
        Some(&sha),
    );
    assert_eq!(
        rr3_esp_part_check(&m, "app-only").unwrap_err().code,
        RR3_MANIFEST,
        "缺 offset 不得跳过覆盖门（烧录会落 0 覆盖引导区）"
    );
}

#[test]
fn full_needs_table() {
    let dir = rr3_tmp("part-none");
    std::fs::write(dir.join("merged.bin"), rr3_table(&rr3_std_rows())).unwrap();
    let m = rr3_man(
        &dir,
        vec![rr3_merged(&dir, "merged.bin", Some(0))],
        None,
        None,
    );
    assert_eq!(
        rr3_esp_part_check(&m, "full").unwrap_err().code,
        RR3_MANIFEST
    );
    rr3_esp_part_check(&m, "erase").unwrap();
}

#[test]
fn placeholder_skip() {
    let dir = rr3_tmp("part-ph");
    let m = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, Some(0))],
        Some("partitions.csv"),
        Some(&"0".repeat(64)),
    );
    rr3_esp_part_check(&m, "app-only").unwrap();
    // 哨兵形制门：只有 path="none" + 64 位全零 sha256 才算"不适用"；坏形不得
    // 静默当未声明跳过 app-only 覆盖门。
    let bad = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, Some(0))],
        Some("none"),
        Some("0"),
    );
    assert_eq!(
        rr3_part_decl(&bad).unwrap_err().code,
        RR3_MANIFEST,
        "短零 sha256 不是合法哨兵"
    );
    let bad = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, Some(0))],
        Some(""),
        Some(&"0".repeat(64)),
    );
    assert_eq!(
        rr3_part_decl(&bad).unwrap_err().code,
        RR3_MANIFEST,
        "空 path 不是合法哨兵"
    );
    let ok = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, Some(0))],
        Some("none"),
        Some(&"0".repeat(64)),
    );
    assert!(rr3_part_decl(&ok).unwrap().is_none(), "规范哨兵视为不适用");
}

#[test]
fn cover_overflow_rej() {
    let dir = rr3_tmp("part-ovf");
    let sha = rr3_csv_sha(&dir);
    let m = rr3_man(
        &dir,
        vec![rr3_art("app.bin", "flash-bin", 0x100, Some(u64::MAX - 8))],
        Some("partitions.csv"),
        Some(&sha),
    );
    let e = rr3_esp_part_check(&m, "app-only").unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(
        e.msg.contains("溢出"),
        "offset+size 溢出须点名拒，不得饱和后误判落在分区内: {}",
        e.msg
    );
}
