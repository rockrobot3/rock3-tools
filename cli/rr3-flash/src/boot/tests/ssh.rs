// SPDX-License-Identifier: Apache-2.0
//! SSH 健康检查测试（S49-407）：BusyBox init 镜像（无 systemctl）与 systemd 双形态。

use super::*;
use std::os::unix::fs::PermissionsExt;

fn rr3_ssh_stub(path: &std::path::Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn rr3_ssh_bin(dir: &std::path::Path, name: &str, body: &str) {
    let d = dir.join("bin");
    std::fs::create_dir_all(&d).unwrap();
    rr3_ssh_stub(&d.join(name), body);
}

fn rr3_ssh_run(dir: &std::path::Path, pidof_rc: i32) -> Result<String, Rr3Err> {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mp, pubhex) = rr3_fixture(dir, "rk3566", false);
    rr3_ssh_bin(
        dir,
        "pidof",
        &format!("#!/bin/sh\necho 123\nexit {pidof_rc}\n"),
    );
    rr3_ssh_bin(dir, "rr3-ctl", "#!/bin/sh\necho status-ok\nexit 0\n");
    rr3_ssh_bin(
        dir,
        "cat",
        "#!/bin/sh\necho 'Linux version 6.6.0-rockrobot3'\necho 'RockRobot3 boot'\nexit 0\n",
    );
    let bin = dir.join("bin");
    let ssh = dir.join("ssh");
    rr3_ssh_stub(
        &ssh,
        &format!(
            "#!/bin/sh\nfor last; do :; done\nPATH='{}' exec /bin/sh -c \"$last\"\n",
            bin.display()
        ),
    );
    let old = std::env::var("RR3_SSH").ok();
    std::env::set_var("RR3_SSH", &ssh);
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
    let vb = rr3_args(&["verify-boot", "--host", "root@rk3566", "--json"]);
    let out = rr3_esp_vboot(&p, &vb);
    match old {
        Some(v) => std::env::set_var("RR3_SSH", v),
        None => std::env::remove_var("RR3_SSH"),
    }
    out
}

#[test]
fn boot_ssh_busybox_without_systemctl() {
    let dir = rr3_tmp("sshbusybox");
    let out = rr3_ssh_run(&dir, 0).expect("无 systemctl 的 BusyBox 镜像应能通过 SSH 健康检查");
    assert!(out.contains("\"ok\":true"), "{out}");
}

#[test]
fn boot_ssh_busybox_rrd_down() {
    let dir = rr3_tmp("sshbusyboxdown");
    let e = rr3_ssh_run(&dir, 1).unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(e.msg.contains("SSH 健康检查失败"), "{}", e.msg);
}

#[test]
fn boot_ssh_health() {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("sshboot");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let ssh = dir.join("ssh");
    rr3_ssh_stub(
        &ssh,
        "#!/bin/sh\ncase \"$*\" in *\"/proc/version\"*) ;; *) exit 9;; esac\necho active\necho \"RockRobot3 boot\"\necho ready\n",
    );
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

/// SSH 输出超长须封顶拒（S49-465）：不无限读，也不与子进程管道互锁到超时。
#[test]
fn boot_ssh_output_cap() {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("sshcap");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let ssh = dir.join("ssh");
    rr3_ssh_stub(
        &ssh,
        "#!/bin/sh\ndd if=/dev/zero bs=1024 count=600 2>/dev/null | tr '\\0' x\n",
    );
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
    let vb = rr3_args(&[
        "verify-boot",
        "--host",
        "pi@board",
        "--timeout",
        "5",
        "--json",
    ]);
    let out = rr3_esp_vboot(&p, &vb);
    match old {
        Some(v) => std::env::set_var("RR3_SSH", v),
        None => std::env::remove_var("RR3_SSH"),
    }
    let e = out.unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(e.msg.contains("SSH 输出超长"), "{}", e.msg);
}

/// SSH 健康检查受 --timeout 上界约束：远端命令卡死时按时杀 ssh 并点名超时。
#[test]
fn boot_ssh_timeout() {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("sshslow");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let ssh = dir.join("ssh");
    rr3_ssh_stub(&ssh, "#!/bin/sh\nsleep 10\n");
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
    let vb = rr3_args(&["verify-boot", "--host", "pi@board", "--timeout", "1"]);
    let t0 = std::time::Instant::now();
    let got = rr3_esp_vboot(&p, &vb);
    let dt = t0.elapsed();
    match old {
        Some(v) => std::env::set_var("RR3_SSH", v),
        None => std::env::remove_var("RR3_SSH"),
    }
    let e = got.unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(e.msg.contains("超时"), "{}", e.msg);
    assert!(
        dt < Duration::from_secs(4),
        "SSH 卡住应按 --timeout 收尾: {dt:?}"
    );
}
