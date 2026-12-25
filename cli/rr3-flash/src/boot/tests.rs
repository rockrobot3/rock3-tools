// SPDX-License-Identifier: Apache-2.0
//! ESP32 启动验证测试（S43-3）：日志夹具覆盖正例/负向/报告。

use super::*;
use crate::args::rr3_parse;
use crate::cmds::rr3_plan_make;
use crate::tests::{rr3_fixture, rr3_tmp};

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

#[test]
fn boot_pass_report() {
    let dir = rr3_tmp("espboot");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    let report = dir.join("report.json");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        log.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
        "--json",
    ]);
    let out = rr3_esp_vboot(&p, &vb).unwrap();
    assert!(out.contains("\"ok\":true"));
    assert!(std::fs::read_to_string(&report)
        .unwrap()
        .contains("verify-boot"));
}

#[test]
fn boot_neg_marker() {
    let dir = rr3_tmp("espbootneg");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    std::fs::write(&log, "RockRobot3 boot\nKernel panic\n").unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
    let e = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
}

#[test]
fn serial_verify_reads_before_timeout() {
    use std::io::Write;
    let dir = rr3_tmp("espbootfifo");
    let fifo = dir.join("ttyFIFO");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        return;
    }
    let (mp, _) = rr3_fixture(&dir, "esp32-s3", false);
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let fw = fifo.clone();
    std::thread::spawn(move || {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&fw) {
            let _ = f.write_all(b"RockRobot3 boot\nready\n");
            let _ = f.flush();
            std::thread::sleep(Duration::from_secs(3));
        }
    });
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        fifo.to_str().unwrap(),
        "--timeout",
        "1",
    ]);
    let out = rr3_esp_vboot(&p, &vb).unwrap();
    assert!(
        out.contains("启动验证 PASS"),
        "不断流串口应在超时窗口内判到标记: {out}"
    );
}

#[test]
fn boot_bad_timeout_and_port() {
    let dir = rr3_tmp("espbootbad");
    let (mp, _) = rr3_fixture(&dir, "esp32-s3", false);
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    for bad in ["abc", "0", "-5"] {
        let vb = rr3_args(&["verify-boot", "--port", "x", "--timeout", bad]);
        let e = rr3_esp_vboot(&p, &vb).unwrap_err();
        assert_eq!(e.code, RR3_USAGE, "--timeout {bad} 应拒");
    }
    let missing = dir.join("nope-tty");
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        missing.to_str().unwrap(),
        "--timeout",
        "5",
    ]);
    let e = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(
        e.msg.contains("打开") && e.msg.contains("失败"),
        "缺串口应点名打开失败而非超时: {}",
        e.msg
    );
    assert!(!e.msg.contains("未返回"), "{}", e.msg);
}

#[test]
fn boot_markers_empty_fail_closed() {
    let dir = rr3_tmp("espbootempty");
    let (mp, _) = rr3_fixture(&dir, "esp32-s3", false);
    let text = std::fs::read_to_string(&mp).unwrap();
    let edited = text.replace("boot_markers = [\"RockRobot3 boot\"]", "boot_markers = []");
    std::fs::write(&mp, edited).unwrap();
    let log = dir.join("boot.log");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
    let e = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST, "空 boot_markers 不得真空通过");
}

#[cfg(unix)]
#[test]
fn boot_report_fifo_not_blocking() {
    let dir = rr3_tmp("espbootrepfifo");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    let report = dir.join("report.json");
    let made = std::process::Command::new("mkfifo")
        .arg(&report)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        return;
    }
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        log.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
    ]);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(rr3_esp_vboot(&p, &vb));
    });
    let got = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("FIFO 报告路径不得阻塞 verify-boot");
    assert!(got.is_ok(), "原子换写应成功替换报告路径");
    assert!(std::fs::read_to_string(&report)
        .unwrap()
        .contains("verify-boot"));
}

#[test]
fn boot_block_target() {
    let dir = rr3_tmp("blkboot");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let log = dir.join("boot.log");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
    assert!(rr3_esp_vboot(&p, &vb).unwrap().contains("PASS"));
}

#[test]
fn boot_rk_target() {
    let dir = rr3_tmp("rkboot");
    let (mp, pubhex) = rr3_fixture(&dir, "rk3566", false);
    let log = dir.join("boot.log");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
    assert!(rr3_esp_vboot(&p, &vb).unwrap().contains("PASS"));
}

#[test]
fn boot_ssh_health() {
    use std::os::unix::fs::PermissionsExt;
    let dir = rr3_tmp("sshboot");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let ssh = dir.join("ssh");
    std::fs::write(
        &ssh,
        "#!/bin/sh\necho active\necho \"RockRobot3 boot\"\necho ready\n",
    )
    .unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let old = std::env::var("RR3_SSH").ok();
    std::env::set_var("RR3_SSH", &ssh);
    let a = rr3_args(&[
        "plan",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--host", "pi@board", "--json"]);
    let out = rr3_esp_vboot(&p, &vb);
    match old {
        Some(v) => std::env::set_var("RR3_SSH", v),
        None => std::env::remove_var("RR3_SSH"),
    }
    assert!(out.unwrap().contains("\"command\":\"verify-boot\""));
}

#[test]
fn boot_k1_k3() {
    for target in ["k1", "k3"] {
        let dir = rr3_tmp(&format!("boot{target}"));
        let (mp, pubhex) = rr3_fixture(&dir, target, false);
        let log = dir.join("boot.log");
        std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
        let a = rr3_args(&[
            "plan",
            "--target",
            target,
            "--artifact",
            mp.to_str().unwrap(),
            "--pubkey",
            &pubhex,
        ]);
        let p = rr3_plan_make(&a).unwrap();
        let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
        assert!(rr3_esp_vboot(&p, &vb).unwrap().contains("PASS"));
    }
}

/// 串口读面配置（unix）：pty 从端（字符设备）经 rr3_port_open 配成 raw 8N1 +
/// 缺省波特率（裸 open 的 tty 停在规范模式与缺省速率，115200 启动日志只会
/// 读成乱码）；无 modem 线的 pty 上清 DTR/RTS 回 ENOTTY 不阻断读面。
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn port_open_configures_raw_tty() {
    let master = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
    assert!(
        master >= 0,
        "posix_openpt 失败: {}",
        std::io::Error::last_os_error()
    );
    assert_eq!(unsafe { libc::grantpt(master) }, 0);
    assert_eq!(unsafe { libc::unlockpt(master) }, 0);
    let name = unsafe { libc::ptsname(master) };
    assert!(!name.is_null(), "ptsname 为空");
    let path =
        std::path::PathBuf::from(unsafe { std::ffi::CStr::from_ptr(name) }.to_str().unwrap());
    let f = rr3_port_open(&path).expect("pty 从端应可打开");
    use std::os::fd::AsRawFd;
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::tcgetattr(f.as_raw_fd(), &mut t) }, 0);
    assert_eq!(t.c_lflag & 0xB, 0, "raw 必须摘除 ISIG/ICANON/ECHO");
    assert_eq!(t.c_oflag & 0x1, 0, "raw 必须摘除 OPOST");
    assert_eq!(unsafe { libc::cfgetispeed(&t) }, libc::B115200);
    assert_eq!(unsafe { libc::cfgetospeed(&t) }, libc::B115200);
    let flags = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETFL) };
    assert_eq!(flags & libc::O_NONBLOCK, 0, "配置后撤除非阻塞位");
    drop(f);
    unsafe { libc::close(master) };
}

/// 报告 tmp 位被换成符号链接时绝不跟链写穿：受害者保持原样、报告照常落盘。
#[cfg(unix)]
#[test]
fn boot_report_tmp_symlink_not_followed() {
    let dir = rr3_tmp("espbootlink");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    let report = dir.join("report.json");
    let victim = dir.join("victim.txt");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    std::fs::write(&victim, "ORIGINAL").unwrap();
    std::os::unix::fs::symlink(&victim, dir.join("report.json.tmp")).unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        log.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
        "--json",
    ]);
    assert!(rr3_esp_vboot(&p, &vb).is_ok());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "ORIGINAL");
    assert!(std::fs::read_to_string(&report)
        .unwrap()
        .contains("verify-boot"));
}
