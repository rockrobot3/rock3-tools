// SPDX-License-Identifier: Apache-2.0
//! RK 备份/恢复夹具：假 sysfs + 假 rkdeveloptool 覆盖正例、设备缺失与 CRC 不符。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;
use std::os::unix::fs::PermissionsExt;

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_view(dir: &Path, pid: &str, bcd: &str) -> RkUsbView {
    let root = dir.join("usb");
    let d = root.join("1-1");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("idVendor"), "2207\n").unwrap();
    std::fs::write(d.join("idProduct"), format!("{pid}\n")).unwrap();
    std::fs::write(d.join("bcdUSB"), format!("{bcd}\n")).unwrap();
    std::fs::write(d.join("busnum"), "1\n").unwrap();
    std::fs::write(d.join("devnum"), "2\n").unwrap();
    RkUsbView { root }
}

fn rr3_tool(dir: &Path) -> (String, PathBuf) {
    let log = dir.join("rk.log");
    let tool = dir.join("rkdeveloptool");
    let body = format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\nif [ \"$1\" = rl ]; then printf '%4096s' '' | tr ' ' 'R' > \"$4\"; fi\nexit 0\n",
        log.display()
    );
    std::fs::write(&tool, body).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    (tool.to_string_lossy().to_string(), log)
}

#[test]
fn rk_backup_recover_roundtrip() {
    let dir = rr3_tmp("rkbk");
    let view = rr3_view(&dir, "350a", "2.01");
    let (tool, log) = rr3_tool(&dir);
    let out = dir.join("rk-backup.bin");
    let b = rr3_args(&[
        "backup",
        "--target",
        "rk3566",
        "--size",
        "0x1000",
        "--out",
        out.to_str().unwrap(),
        "--json",
    ]);
    let out_json = rr3_rk_backup_with(&tool, &view, &b).unwrap();
    assert!(out_json.contains("\"command\":\"backup\""), "{out_json}");
    assert_eq!(std::fs::metadata(&out).unwrap().len(), 4096);
    assert!(crate::bkmeta::rr3_bk_meta_path(&out).exists());
    let rec = rr3_args(&[
        "recover",
        "--target",
        "rk3566",
        "--from",
        out.to_str().unwrap(),
        "--yes",
    ]);
    let r = rr3_rk_recover_with(&tool, &view, &rec).unwrap();
    assert!(r.contains("恢复 PASS"), "{r}");
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("rl 0 8 "), "{calls}");
    assert!(calls.contains("wl 0 /proc/self/fd/"), "{calls}");
}

#[test]
fn rk_backup_missing_device() {
    let dir = rr3_tmp("rkbknodev");
    std::fs::create_dir_all(dir.join("usb")).unwrap();
    let view = RkUsbView {
        root: dir.join("usb"),
    };
    let (tool, _) = rr3_tool(&dir);
    let out = dir.join("bk.bin");
    let b = rr3_args(&[
        "backup",
        "--target",
        "rk3566",
        "--size",
        "0x1000",
        "--out",
        out.to_str().unwrap(),
    ]);
    let e = rr3_rk_backup_with(&tool, &view, &b).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert!(e.msg.contains("未发现 Rockchip"), "{}", e.msg);
    assert!(!out.exists(), "设备缺失不得产出备份");
}

#[test]
fn rk_recover_crc_mismatch_rejects() {
    let dir = rr3_tmp("rkbkcrc");
    let view = rr3_view(&dir, "350a", "2.01");
    let (tool, log) = rr3_tool(&dir);
    let out = dir.join("bk.bin");
    let b = rr3_args(&[
        "backup",
        "--target",
        "rk3566",
        "--size",
        "0x1000",
        "--out",
        out.to_str().unwrap(),
    ]);
    rr3_rk_backup_with(&tool, &view, &b).unwrap();
    let mut data = std::fs::read(&out).unwrap();
    data[0] ^= 0xFF;
    std::fs::write(&out, data).unwrap();
    let rec = rr3_args(&[
        "recover",
        "--target",
        "rk3566",
        "--from",
        out.to_str().unwrap(),
        "--yes",
    ]);
    let e = rr3_rk_recover_with(&tool, &view, &rec).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("不符"), "{}", e.msg);
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(!calls.contains("wl "), "CRC 不符不得调用写工具: {calls}");
}

#[test]
fn rk_maskrom_recover_needs_loader() {
    let dir = rr3_tmp("rkbkmask");
    let view = rr3_view(&dir, "330c", "1.10");
    let (tool, _) = rr3_tool(&dir);
    let out = dir.join("bk.bin");
    let b = rr3_args(&[
        "backup",
        "--target",
        "rk3566",
        "--size",
        "0x1000",
        "--out",
        out.to_str().unwrap(),
    ]);
    rr3_rk_backup_with(&tool, &view, &b).unwrap();
    let rec = rr3_args(&[
        "recover",
        "--target",
        "rk3566",
        "--from",
        out.to_str().unwrap(),
        "--yes",
    ]);
    let e = rr3_rk_recover_with(&tool, &view, &rec).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert!(e.msg.contains("--loader"), "{}", e.msg);
}
