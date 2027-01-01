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

fn rr3_host_fixture(phase: &str) -> String {
    let rows: String = [
        "rr3-act",
        "rr3-brain",
        "rr3-connect",
        "rr3-interact",
        "rr3-power",
        "rr3-sense",
    ]
    .iter()
    .map(|n| {
        let ph = if *n == "rr3-act" { phase } else { "running" };
        format!("{n} 1 {ph} 100 5000 10 120 20 0 0 false")
    })
    .collect::<Vec<_>>()
    .join("\n");
    format!(
        "RR3_HEALTH rrd=active\nRR3_HEALTH panel=ok\nRR3_HEALTH stable=5\n{{\"ok\":true,\"module\":\"rr3-interact\",\"version\":\"0.0.8\"}}\nNAME  TASK  PHASE\n{rows}\nboot = tier=host audio=null\nNAME  TASK  PHASE  HB_MS  WD_MS  SINCE_BEAT_MS  PEAK_MS  BOOT_MS  FAN_DROP  CRASH  EXHAUSTED\n{rows}\nrestart_exhausted=0 watchdog_overruns=0\n"
    )
}

#[test]
fn vboot_host_ssh_and_priority() {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("vbunifyhost");
    let (p, _) = rr3_unify_plan(&dir, "host-distro");
    let body = rr3_host_fixture("running");
    let ssh = rr3_unify_ssh(&dir, &format!("#!/bin/sh\ncat <<'EOF'\n{body}EOF\n"));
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
fn vboot_host_health_degraded() {
    let _g = RR3_SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = rr3_tmp("vbunifydeg");
    let (p, _) = rr3_unify_plan(&dir, "host-distro");
    let body = rr3_host_fixture("degraded");
    let ssh = rr3_unify_ssh(&dir, &format!("#!/bin/sh\ncat <<'EOF'\n{body}EOF\n"));
    let old = std::env::var("RR3_SSH").ok();
    std::env::set_var("RR3_SSH", &ssh);
    let a = rr3_args(&["verify-boot", "--host", "root@host", "--json"]);
    let out = rr3_esp_vboot(&p, &a);
    match old {
        Some(v) => std::env::set_var("RR3_SSH", v),
        None => std::env::remove_var("RR3_SSH"),
    }
    let e = out.unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(e.msg.contains("健康门="), "{}", e.msg);
    assert!(e.msg.contains("rr3-act=degraded"), "{}", e.msg);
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
