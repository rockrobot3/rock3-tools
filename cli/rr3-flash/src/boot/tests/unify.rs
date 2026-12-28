// SPDX-License-Identifier: Apache-2.0
//! 启动验证统一判据测试（S49-543，R3-a4）：SSH/串口优先级、host 健康路径与三负例点名。

use super::*;
use std::os::unix::fs::PermissionsExt;

fn rr3_unify_plan(dir: &std::path::Path, target: &str) -> (Rr3Plan, std::path::PathBuf) {
    let (mp, pubhex) = rr3_fixture(dir, target, false);
    let log = dir.join("boot.log");
    let a = rr3_args(&[
        "plan",
        "--target",
        target,
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    (rr3_plan_make(&a).unwrap(), log)
}

fn rr3_unify_ssh(dir: &std::path::Path, body: &str) -> String {
    let p = dir.join("ssh");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().to_string()
}

#[test]
fn vboot_host_ssh_and_priority() {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("vbunifyhost");
    let (p, _) = rr3_unify_plan(&dir, "host-distro");
    let ssh = rr3_unify_ssh(
        &dir,
        "#!/bin/sh\necho 'Linux version 6.6.0-rockrobot3'\necho 'RockRobot3 boot'\necho ready\n",
    );
    let old = std::env::var("RR3_SSH").ok();
    std::env::set_var("RR3_SSH", &ssh);
    let a = rr3_args(&["verify-boot", "--host", "root@host", "--json"]);
    let out = rr3_esp_vboot(&p, &a);
    let both = rr3_args(&[
        "verify-boot",
        "--host",
        "root@host",
        "--port",
        dir.join("missing-tty").to_str().unwrap(),
        "--json",
    ]);
    let out2 = rr3_esp_vboot(&p, &both);
    match old {
        Some(v) => std::env::set_var("RR3_SSH", v),
        None => std::env::remove_var("RR3_SSH"),
    }
    let out = out.unwrap();
    assert!(out.contains("\"source\":\"ssh\""), "{out}");
    assert!(out.contains("\"port\":\"root@host\""), "{out}");
    let out2 = out2.expect("同时给 --host/--port 时 SSH 优先");
    assert!(out2.contains("\"source\":\"ssh\""), "{out2}");
    let neither = rr3_args(&["verify-boot", "--json"]);
    let e = rr3_esp_vboot(&p, &neither).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(
        e.msg.contains("--host") && e.msg.contains("--port"),
        "{}",
        e.msg
    );
}

#[test]
fn vboot_three_negative_fixtures() {
    let dir = rr3_tmp("vbunifyneg");
    let (p, log) = rr3_unify_plan(&dir, "esp32-s3");
    std::fs::write(&log, "booting\n").unwrap();
    let a = rr3_args(&["verify-boot", "--port", log.to_str().unwrap(), "--json"]);
    let miss = rr3_esp_vboot(&p, &a).unwrap_err();
    assert_eq!(miss.code, RR3_VERIFY_BOOT);
    assert!(miss.msg.contains("缺标记=RockRobot3 boot"), "{}", miss.msg);
    assert!(miss.msg.contains("source=serial"), "{}", miss.msg);

    std::fs::write(&log, "RockRobot3 boot\nKernel panic\n").unwrap();
    let neg = rr3_esp_vboot(&p, &a).unwrap_err();
    assert_eq!(neg.code, RR3_VERIFY_BOOT);
    assert!(neg.msg.contains("命中负标记=Kernel panic"), "{}", neg.msg);

    let fifo = dir.join("ttyFIFO");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        return;
    }
    use std::io::Write;
    let fw = fifo.clone();
    std::thread::spawn(move || {
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(&fw) {
            let _ = f.write_all(b"booting\n");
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
    let t0 = std::time::Instant::now();
    let to = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(to.code, RR3_VERIFY_BOOT);
    assert!(to.msg.contains("超时"), "{}", to.msg);
    assert!(to.msg.contains("缺标记=RockRobot3 boot"), "{}", to.msg);
    assert!(t0.elapsed() < Duration::from_secs(4));
}
