// SPDX-License-Identifier: Apache-2.0
//! ESP32 启动验证测试（S43-3）：日志夹具覆盖正例/负向/报告。

use super::*;
use crate::args::rr3_parse;
use crate::cmds::rr3_plan_make;
use crate::tests::{rr3_fixture, rr3_tmp};
use std::time::Duration;

mod baud;
mod caps;
mod diag;
mod host;
mod ssh;
mod unify;

pub(super) static RR3_SSH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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

/// 报告临时名 pid 唯一（S49-423）：`{rp}.tmp` 被目录占据也不得卡死报告写入。
#[test]
fn boot_report_tmp_collision() {
    let dir = rr3_tmp("espbootrep");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    let report = dir.join("report.json");
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
    std::fs::create_dir(dir.join("report.json.tmp")).unwrap();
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
    rr3_esp_vboot(&p, &vb).unwrap();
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
            let _ = f.write_all(b"RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n");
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
    for bad in ["abc", "0", "-5", "86401", "18446744073709551615"] {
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
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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

#[cfg(target_os = "linux")]
#[test]
fn boot_pty_waits_markers() {
    use std::io::Write;
    use std::os::unix::io::FromRawFd;
    let dir = rr3_tmp("ptyboot");
    let (mp, pubhex) = rr3_fixture(&dir, "rk3566", false);
    let (mfd, pts) = unsafe {
        let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(fd >= 0);
        assert_eq!(libc::grantpt(fd), 0);
        assert_eq!(libc::unlockpt(fd), 0);
        let name = libc::ptsname(fd);
        assert!(!name.is_null());
        let s = std::ffi::CStr::from_ptr(name).to_str().unwrap().to_string();
        (fd, s)
    };
    let mut mf = unsafe { std::fs::File::from_raw_fd(mfd) };
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        mf.write_all(b"RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
        mf.flush().unwrap();
        std::thread::sleep(Duration::from_millis(300));
    });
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
    let vb = rr3_args(&["verify-boot", "--port", &pts, "--timeout", "8"]);
    let t0 = std::time::Instant::now();
    let out = rr3_esp_vboot(&p, &vb);
    let dt = t0.elapsed();
    writer.join().unwrap();
    assert!(out.unwrap().contains("PASS"));
    assert!(dt < Duration::from_secs(3), "命中标记应提前收尾: {dt:?}");
}

#[test]
fn boot_k1_k3() {
    for target in ["k1", "k3"] {
        let dir = rr3_tmp(&format!("boot{target}"));
        let (mp, pubhex) = rr3_fixture(&dir, target, false);
        let log = dir.join("boot.log");
        std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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

/// 报告 tmp 位被换成符号链接时绝不跟链写穿：受害者保持原样、报告照常落盘。
#[cfg(unix)]
#[test]
fn boot_report_tmp_symlink_not_followed() {
    let dir = rr3_tmp("espbootlink");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    let report = dir.join("report.json");
    let victim = dir.join("victim.txt");
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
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
