// SPDX-License-Identifier: Apache-2.0
//! ESP32 备份/恢复测试（S43-4）：假 esptool 写回读产物与参数断言。

use super::*;
use crate::args::rr3_parse;
use crate::targets::rr3_target_find;
use crate::tests::rr3_tmp;

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_fake(dir: &Path, log: &Path) -> String {
    let p = dir.join("fake-esptool");
    let body = format!(
        "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" > '{}'\nlast=\"${{@: -1}}\"\nif [[ \"$*\" == *read_flash* ]]; then printf '%4096s' '' | tr ' ' 'A' > \"$last\"; fi\nexit 0\n",
        log.display()
    );
    std::fs::write(&p, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mut perm = std::fs::metadata(&p).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&p, perm).unwrap();
    p.display().to_string()
}

#[test]
fn esp_backup_and_recover() {
    let dir = rr3_tmp("espbk");
    let log = dir.join("args.log");
    let out = dir.join("backup.bin");
    let tool = rr3_fake(&dir, &log);
    let t = rr3_target_find("esp32-s3").unwrap();
    let a = rr3_args(&[
        "backup",
        "--target",
        "esp32-s3",
        "--port",
        "/dev/fake-esp",
        "--size",
        "0x1000",
        "--out",
        out.to_str().unwrap(),
    ]);
    let r = rr3_esp_backup_with(&tool, &t, &a).unwrap();
    assert_eq!(r.action, "read_flash");
    assert_eq!(r.size, 4096);
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("read_flash 0x0 0x1000"));
    let short = rr3_args(&[
        "backup",
        "--target",
        "esp32-s3",
        "--port",
        "/dev/fake-esp",
        "--size",
        "0x2000",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(
        rr3_esp_backup_with(&tool, &t, &short).unwrap_err().code,
        RR3_INTEGRITY,
        "实得长度不足请求容量不得判备份 PASS"
    );
    let zero = rr3_args(&[
        "backup",
        "--target",
        "esp32-s3",
        "--port",
        "/dev/fake-esp",
        "--size",
        "0",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(
        rr3_esp_backup_with(&tool, &t, &zero).unwrap_err().code,
        RR3_USAGE
    );
    let rec = rr3_args(&[
        "recover",
        "--target",
        "esp32-s3",
        "--port",
        "/dev/fake-esp",
        "--from",
        out.to_str().unwrap(),
        "--yes",
    ]);
    let r2 = rr3_esp_recover_with(&tool, &t, &rec).unwrap();
    assert_eq!(r2.action, "write_flash");
    let logged2 = std::fs::read_to_string(&log).unwrap();
    assert!(logged2.contains("write_flash 0x0"));
    assert!(
        logged2.contains("/proc/self/fd/"),
        "恢复工具须读同 inode fd 路径（防换包）: {logged2}"
    );
}

#[test]
fn esp_recover_requires_yes_and_file() {
    let t = rr3_target_find("esp32-classic").unwrap();
    let a = rr3_args(&[
        "recover",
        "--target",
        "esp32-classic",
        "--port",
        "/dev/fake-esp",
        "--from",
        "/no/such",
    ]);
    assert_eq!(
        rr3_esp_recover_with("esptool", &t, &a).unwrap_err().code,
        RR3_USAGE
    );
    let a2 = rr3_args(&[
        "recover",
        "--target",
        "esp32-classic",
        "--port",
        "/dev/fake-esp",
        "--from",
        "/no/such",
        "--yes",
    ]);
    assert_eq!(
        rr3_esp_recover_with("esptool", &t, &a2).unwrap_err().code,
        RR3_INTEGRITY
    );
}

#[test]
fn esp_backup_symlink_rejected() {
    let dir = rr3_tmp("espsym");
    let log = dir.join("args.log");
    let tool = rr3_fake(&dir, &log);
    let t = rr3_target_find("esp32-s3").unwrap();
    let real = dir.join("real.bin");
    std::fs::write(&real, vec![b'A'; 16]).unwrap();
    let link = dir.join("link.bin");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let bk = rr3_args(&[
        "backup",
        "--target",
        "esp32-s3",
        "--port",
        "/dev/fake-esp",
        "--size",
        "0x1000",
        "--out",
        link.to_str().unwrap(),
    ]);
    assert_eq!(
        rr3_esp_backup_with(&tool, &t, &bk).unwrap_err().code,
        RR3_INTEGRITY,
        "备份输出为符号链接须拒"
    );
    let rec = rr3_args(&[
        "recover",
        "--target",
        "esp32-s3",
        "--port",
        "/dev/fake-esp",
        "--from",
        link.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(
        rr3_esp_recover_with(&tool, &t, &rec).unwrap_err().code,
        RR3_INTEGRITY,
        "恢复源为符号链接须拒"
    );
    assert!(!log.exists(), "预检拒后不得调用 esptool 写设备");
}

fn rr3_bk_view(dir: &Path) -> (crate::block::Rr3SysView<'static>, PathBuf) {
    let sys = dir.join("sys");
    let dev = dir.join("sdz");
    std::fs::create_dir_all(sys.join("sdz/queue")).unwrap();
    std::fs::write(
        &dev,
        (0..8192).map(|i| (i % 251) as u8).collect::<Vec<u8>>(),
    )
    .unwrap();
    std::fs::write(sys.join("sdz/size"), "16\n").unwrap();
    std::fs::write(sys.join("sdz/queue/logical_block_size"), "512\n").unwrap();
    std::fs::write(sys.join("sdz/removable"), "1\n").unwrap();
    let mounts = dir.join("mounts");
    std::fs::write(&mounts, "tmpfs /tmp tmpfs rw 0 0\n").unwrap();
    let view = crate::block::Rr3SysView {
        sys_root: Box::leak(sys.into_boxed_path()),
        mounts: Box::leak(mounts.into_boxed_path()),
        mountinfo: Box::leak(dir.join("mountinfo").into_boxed_path()),
        dev_block: Box::leak(dir.join("dev/block").into_boxed_path()),
    };
    (view, dev)
}

/// R3-a2：块设备（pi4b/k1/k3）备份正例 + CRC 不符负例（恢复前拒，零写盘）。
#[test]
fn blk_backup_crc_roundtrip() {
    for target in ["pi4b", "k1", "k3"] {
        let dir = rr3_tmp(&format!("blkbk-{target}"));
        let (view, dev) = rr3_bk_view(&dir);
        let out = dir.join("bk.bin");
        let a = rr3_args(&[
            "backup",
            "--target",
            target,
            "--device",
            dev.to_str().unwrap(),
            "--size",
            "0x1000",
            "--out",
            out.to_str().unwrap(),
            "--json",
        ]);
        let j = rr3_blk_backup_with(&view, &a).unwrap();
        assert!(j.contains("\"adapter\":\"block\""), "{j}");
        assert_eq!(std::fs::read(&out).unwrap().len(), 4096);
        assert!(crate::bkmeta::rr3_bk_meta_path(&out).exists());
        let mut data = std::fs::read(&out).unwrap();
        data[10] ^= 0xFF;
        std::fs::write(&out, data).unwrap();
        let before = std::fs::read(&dev).unwrap();
        let rec = rr3_args(&[
            "recover",
            "--target",
            target,
            "--device",
            dev.to_str().unwrap(),
            "--from",
            out.to_str().unwrap(),
            "--yes",
        ]);
        let e = crate::blk::rr3_blk_recover_with(&view, &rec).unwrap_err();
        assert_eq!(e.code, RR3_INTEGRITY);
        assert!(e.msg.contains("不符"), "{}", e.msg);
        assert_eq!(std::fs::read(&dev).unwrap(), before, "CRC 不符不得写设备");
    }
}

#[test]
fn blk_backup_missing_device() {
    let dir = rr3_tmp("blkbkmiss");
    let (view, _dev) = rr3_bk_view(&dir);
    let out = dir.join("bk.bin");
    let a = rr3_args(&[
        "backup",
        "--target",
        "pi4b",
        "--device",
        dir.join("no-dev").to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    let e = rr3_blk_backup_with(&view, &a).unwrap_err();
    assert_eq!(e.code, crate::err::RR3_TARGET);
    assert!(!out.exists());
}
