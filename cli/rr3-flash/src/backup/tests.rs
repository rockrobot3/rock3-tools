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
