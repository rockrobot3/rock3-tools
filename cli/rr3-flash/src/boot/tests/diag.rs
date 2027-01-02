// SPDX-License-Identifier: Apache-2.0
//! 启动验证诊断面测试（S49-115）：失败报告点名缺标记/命中负标记，SSH 主机参数防注入。

use super::*;

fn rr3_diag_plan(dir: &std::path::Path) -> (Rr3Plan, std::path::PathBuf) {
    let (mp, _) = rr3_fixture(dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
    ]);
    (rr3_plan_make(&a).unwrap(), log)
}

#[test]
fn boot_fail_report_names_markers() {
    let dir = rr3_tmp("espbootdiag");
    let (p, log) = rr3_diag_plan(&dir);
    let report = dir.join("report.json");
    std::fs::write(&log, "Kernel panic\n").unwrap();
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        log.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
        "--json",
    ]);
    let e = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(e.msg.contains("缺标记=RockRobot3 boot"), "{}", e.msg);
    assert!(e.msg.contains("命中负标记=Kernel panic"), "{}", e.msg);
    let txt = std::fs::read_to_string(&report).unwrap();
    assert!(txt.contains("\"ok\":false"), "{txt}");
    assert!(
        txt.contains("\"missing_markers\":[\"RockRobot3 boot\"]"),
        "{txt}"
    );
    assert!(txt.contains("\"negative_hits\":1"), "{txt}");
    assert!(
        txt.contains("\"negative_markers_hit\":[\"Kernel panic\"]"),
        "{txt}"
    );
}

#[test]
fn boot_pass_report_empty_diag() {
    let dir = rr3_tmp("espbootdiagpass");
    let (p, log) = rr3_diag_plan(&dir);
    let report = dir.join("report.json");
    std::fs::write(&log, "RockRobot3 boot\n[periph] capabilities features=esp32s3,voice-local,face,playout,autonomy,cloud audio.barge_in=false voice_local=true spool=true psram=true degraded=none\nready\n").unwrap();
    let vb = rr3_args(&[
        "verify-boot",
        "--port",
        log.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
        "--json",
    ]);
    let out = rr3_esp_vboot(&p, &vb).unwrap();
    assert!(out.contains("\"ok\":true"), "{out}");
    assert!(out.contains("\"missing_markers\":[]"), "{out}");
    assert!(out.contains("\"negative_hits\":0"), "{out}");
}

#[test]
fn boot_marker_schema_fail_closed() {
    let bad = "[verify]\nboot_markers = [\"ok\", 1]\n";
    let e = rr3_boot_doc(bad).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(e.msg.contains("boot_markers[1] 须为字符串"), "{}", e.msg);
    let bad = "[verify]\nboot_markers = [\"ok\"]\nnegative_markers = \"Kernel panic\"\n";
    let e = rr3_boot_doc(bad).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(
        e.msg.contains("negative_markers 须为字符串数组"),
        "{}",
        e.msg
    );
}

#[test]
fn boot_ssh_host_option_rejected() {
    let dir = rr3_tmp("espbootsshinj");
    let (p, _) = rr3_diag_plan(&dir);
    let vb = rr3_args(&["verify-boot", "--host", "-oProxyCommand=id"]);
    let e = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(e.code, RR3_USAGE, "以 - 开头的主机名应拒");
}

#[test]
fn boot_missing_ready_fails_closed() {
    let pos = vec![
        "[periph] surface=esp-rs-std".to_string(),
        "[periph] chip=esp32 ".to_string(),
        "[periph] boot stage=ready".to_string(),
    ];
    let neg = vec!["启动失败".to_string(), "显式停机".to_string()];
    let text =
        "[periph] surface=esp-rs-std crate=esp32-periph-base\n[periph] chip=esp32 pins=classic\n";
    let ev = rr3_boot_eval(text, &pos, &neg, "rk3566");
    assert!(!ev.ok(), "缺最终 ready 标记必须判失败");
    assert!(ev.missing.iter().any(|m| m.contains("boot stage=ready")));
    let failed = format!("{text}启动失败：oled init");
    let ev2 = rr3_boot_eval(&failed, &pos, &neg, "rk3566");
    assert!(!ev2.ok(), "命中负标记必须判失败");
    assert!(ev2.hit.iter().any(|m| m.contains("启动失败")));
}

#[test]
fn boot_stop_early_on_negative() {
    let pos = vec!["a".to_string(), "b".to_string()];
    let neg = vec!["启动失败".to_string()];
    assert!(&crate::boot::port::rr3_boot_stop("启动失败：x", &pos, &neg));
    assert!(!crate::boot::port::rr3_boot_stop("a", &pos, &neg));
    assert!(&crate::boot::port::rr3_boot_stop("a b", &pos, &neg));
}
