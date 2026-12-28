// SPDX-License-Identifier: Apache-2.0
//! 启动验证串口波特率测试（S49-110）：目标契约缺省、`--baud` 覆盖与坏值拒绝。

use super::*;
use crate::boot::port::rr3_port_open;

/// 串口读面配置（unix）：pty 从端（字符设备）经 rr3_port_open 配成 raw 8N1 +
/// 指定波特率（裸 open 的 tty 停在规范模式与缺省速率，启动日志只会读成乱码）；
/// 无 modem 线的 pty 上清 DTR/RTS 回 ENOTTY 不阻断读面。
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
    let f = rr3_port_open(&path, 115_200).expect("pty 从端应可打开");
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
    let f2 = rr3_port_open(&path, 1_500_000).expect("pty 从端按 1500000 重开");
    let mut t2: libc::termios = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::tcgetattr(f2.as_raw_fd(), &mut t2) }, 0);
    assert_eq!(unsafe { libc::cfgetispeed(&t2) }, libc::B1500000);
    assert_eq!(unsafe { libc::cfgetospeed(&t2) }, libc::B1500000);
    drop(f2);
    unsafe { libc::close(master) };
}

/// 波特率缺省取目标契约（RK3566 console 1500000，ESP 115200），`--baud` 可显式
/// 覆盖且坏值拒（不得静默回缺省）；文本与报告都点名实际波特率。
#[test]
fn boot_baud_target_default_and_override() {
    let d_esp = rr3_tmp("espbootbaud-esp");
    let (mp, pubhex) = rr3_fixture(&d_esp, "esp32-s3", false);
    let log = d_esp.join("boot.log");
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
    let p_esp = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
    assert_eq!(rr3_boot_baud(&p_esp, &vb).unwrap(), 115_200);

    let d_rk = rr3_tmp("espbootbaud-rk");
    let (mp_rk, pubhex_rk) = rr3_fixture(&d_rk, "rk3566", false);
    let log_rk = d_rk.join("boot.log");
    std::fs::write(&log_rk, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
    let ar = rr3_args(&[
        "plan",
        "--target",
        "rk3566",
        "--artifact",
        mp_rk.to_str().unwrap(),
        "--pubkey",
        &pubhex_rk,
    ]);
    let p_rk = rr3_plan_make(&ar).unwrap();
    let vbr = rr3_args(&[
        "verify-boot",
        "--port",
        log_rk.to_str().unwrap(),
        "--report",
        d_rk.join("r.json").to_str().unwrap(),
    ]);
    assert_eq!(rr3_boot_baud(&p_rk, &vbr).unwrap(), 1_500_000);
    let out = rr3_esp_vboot(&p_rk, &vbr).unwrap();
    assert!(out.contains("baud=1500000"), "{out}");
    assert!(std::fs::read_to_string(d_rk.join("r.json"))
        .unwrap()
        .contains("\"baud\":1500000"));

    let over = rr3_args(&["verify-boot", "--port", "x", "--baud", "921600"]);
    assert_eq!(rr3_boot_baud(&p_rk, &over).unwrap(), 921_600);
    for bad in ["abc", "0", "-5"] {
        let b = rr3_args(&["verify-boot", "--port", "x", "--baud", bad]);
        assert_eq!(rr3_boot_baud(&p_rk, &b).unwrap_err().code, RR3_USAGE);
    }
}
