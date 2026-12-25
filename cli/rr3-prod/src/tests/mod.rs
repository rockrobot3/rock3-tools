// SPDX-License-Identifier: Apache-2.0
//! 工位配置校验与扫码缓存测试。

use crate::args::rr3_dispatch;
use crate::scan::rr3_scan_append;
use crate::station::{rr3_station_parse, Station};

const STATION_TOML: &str = r#"schema = "rock3.station.v1"
station = "ft-01"
sku = "pi4b-solo"
channel = "factory"
allowed_actions = ["test", "label"]
test_limits_profile = "pi4b-full"
network_policy = "lan"
role = "test"
"#;

fn rr3_tmp(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rr3-prod-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rr3_station() -> Station {
    rr3_station_parse(STATION_TOML).unwrap()
}

#[test]
fn station_parse_ok() {
    let st = rr3_station();
    assert_eq!(st.id, "ft-01");
    assert_eq!(st.sku, "pi4b-solo");
    assert_eq!(st.actions, vec!["test", "label"]);
    assert_eq!(st.net, "lan");
    assert_eq!(st.role, "test");
}

#[test]
fn station_bad_key() {
    let bad = format!("{STATION_TOML}token = \"secret\"\n");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_sku() {
    let bad = STATION_TOML.replace("pi4b-solo", "unknown-sku");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_no_actions() {
    let bad = STATION_TOML.replace("[\"test\", \"label\"]", "[]");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_net() {
    let bad = STATION_TOML.replace("\"lan\"", "\"wan\"");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_role() {
    let bad = STATION_TOML.replace("\"test\"\n", "\"admin\"\n");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_bad_id() {
    let bad = STATION_TOML.replace("ft-01", "FT_01");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn station_role_denied() {
    let bad = STATION_TOML.replace("role = \"test\"", "role = \"flash\"");
    assert_eq!(rr3_station_parse(&bad).unwrap_err().code, "config");
}

#[test]
fn scan_appends_line() {
    let dir = rr3_tmp("scan");
    let ledger = dir.join("ledger/scans.jsonl");
    let st = rr3_station();
    let line = rr3_scan_append(&st, "RK3A0001", "test", ledger.to_str().unwrap()).unwrap();
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["sn"], "RK3A0001");
    assert_eq!(v["station"], "ft-01");
    assert_eq!(v["result"], "accepted");
    let text = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.ends_with('\n'));
}

#[test]
fn scan_bad_sn() {
    let dir = rr3_tmp("sn");
    let ledger = dir.join("s.jsonl");
    let st = rr3_station();
    assert_eq!(
        rr3_scan_append(&st, "rk3a0001", "test", ledger.to_str().unwrap())
            .unwrap_err()
            .code,
        "usage"
    );
    assert!(!ledger.exists());
}

#[test]
fn scan_bad_action() {
    let dir = rr3_tmp("act");
    let ledger = dir.join("s.jsonl");
    let st = rr3_station();
    assert_eq!(
        rr3_scan_append(&st, "RK3A0001", "flash", ledger.to_str().unwrap())
            .unwrap_err()
            .code,
        "usage"
    );
    assert!(!ledger.exists());
}

#[test]
fn dispatch_station() {
    let dir = rr3_tmp("dstat");
    let cfg = dir.join("station.toml");
    std::fs::write(&cfg, STATION_TOML).unwrap();
    let argv: Vec<String> = vec![
        "station".into(),
        "check".into(),
        "--config".into(),
        cfg.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    assert!(out.contains("\"command\":\"station\""));
}

#[test]
fn dispatch_scan() {
    let dir = rr3_tmp("dscan");
    let cfg = dir.join("station.toml");
    let ledger = dir.join("scans.jsonl");
    std::fs::write(&cfg, STATION_TOML).unwrap();
    let argv: Vec<String> = vec![
        "scan".into(),
        "--config".into(),
        cfg.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0002".into(),
        "--action".into(),
        "test".into(),
        "--ledger".into(),
        ledger.to_string_lossy().into_owned(),
    ];
    let out = rr3_dispatch(&argv).unwrap();
    assert!(out.contains("扫码 PASS"));
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
}

#[test]
fn dispatch_unknown() {
    let argv: Vec<String> = vec!["nope".into()];
    assert_eq!(rr3_dispatch(&argv).unwrap_err().code, "usage");
}

#[test]
fn write_atomic_ok() {
    let dir = rr3_tmp("atom");
    let out = dir.join("a.json");
    let p = out.to_string_lossy().into_owned();
    crate::fleet::rr3_write_atomic(&p, "{\"a\":1}\n").unwrap();
    crate::fleet::rr3_write_atomic(&p, "{\"a\":2}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "{\"a\":2}\n");
    let tmp_left = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        })
        .count();
    assert_eq!(tmp_left, 0);
}

#[cfg(unix)]
#[test]
fn write_atomic_no_symlink_follow() {
    let dir = rr3_tmp("atomlink");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "untouched").unwrap();
    let link = dir.join("tmp-link");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let f = crate::fleet::rr3_open_new(link.to_str().unwrap());
    assert!(f.is_ok(), "独占建应换掉预置链接而不是跟链写穿");
    drop(f);
    assert_eq!(
        std::fs::read_to_string(&victim).unwrap(),
        "untouched",
        "链接目标不得被写"
    );
}

/// 追加写口拒符号链接：不跟链写穿目标文件。
#[cfg(unix)]
#[test]
fn append_symlink_rejected() {
    let dir = rr3_tmp("applink");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "untouched").unwrap();
    let link = dir.join("ledger.jsonl");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let e = crate::scan::rr3_append_line(link.to_str().unwrap(), "{}").unwrap_err();
    assert!(e.msg.contains("符号链接"), "{e:?}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
}

#[cfg(unix)]
#[test]
fn append_fifo_not_blocking() {
    let dir = rr3_tmp("appfifo");
    let ledger = dir.join("scan.jsonl");
    let ok = std::process::Command::new("mkfifo")
        .arg(&ledger)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return;
    }
    let st = rr3_station();
    let path = ledger.to_string_lossy().into_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    let p2 = path.clone();
    std::thread::spawn(move || {
        let _ = tx.send(rr3_scan_append(&st, "RK3A0001", "test", &p2));
    });
    let got = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("FIFO 台账不得阻塞追加");
    assert!(got.is_err(), "FIFO 台账必须拒写");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::scan::rr3_append_line(&path, "{\"a\":1}"));
    });
    let got = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("FIFO 台账不得阻塞追加");
    let e = got.expect_err("FIFO 台账必须拒写");
    assert!(e.msg.contains("不是普通文件"), "{}", e.msg);
}

#[test]
fn scan_dup_rejected() {
    let dir = rr3_tmp("dup");
    let ledger = dir.join("scans.jsonl");
    let st = rr3_station();
    let p = ledger.to_str().unwrap();
    rr3_scan_append(&st, "RK3A0001", "test", p).unwrap();
    let e = rr3_scan_append(&st, "RK3A0001", "test", p).unwrap_err();
    assert_eq!(e.code, "usage");
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 1);
    rr3_scan_append(&st, "RK3A0001", "label", p).unwrap();
    assert_eq!(std::fs::read_to_string(&ledger).unwrap().lines().count(), 2);
}

#[test]
fn scan_corrupt_ledger() {
    let dir = rr3_tmp("scanbad");
    let ledger = dir.join("scans.jsonl");
    std::fs::write(&ledger, "{\"sn\":\"RK3A0001\"}\n{bad\n").unwrap();
    let st = rr3_station();
    let err = rr3_scan_append(&st, "RK3A0002", "test", ledger.to_str().unwrap()).unwrap_err();
    assert_eq!(err.code, "config");
    assert!(err.msg.contains("第 2 行"));
}

fn scan_args(cfg: &std::path::Path, led: &std::path::Path, extra: &[&str]) -> Vec<String> {
    let mut argv: Vec<String> = vec![
        "scan".into(),
        "--config".into(),
        cfg.to_string_lossy().into_owned(),
        "--sn".into(),
        "RK3A0001".into(),
        "--action".into(),
        "test".into(),
        "--ledger".into(),
        led.to_string_lossy().into_owned(),
    ];
    argv.extend(extra.iter().map(|s| s.to_string()));
    argv
}

#[test]
fn scan_audit_ok() {
    let dir = rr3_tmp("scanaud");
    let cfg = dir.join("station.toml");
    let ledger = dir.join("scans.jsonl");
    let audit = dir.join("audit.jsonl");
    std::fs::write(&cfg, STATION_TOML).unwrap();
    let audit_s = audit.to_string_lossy().into_owned();
    let ok = scan_args(&cfg, &ledger, &["--audit", &audit_s, "--actor", "op-07"]);
    assert!(rr3_dispatch(&ok).unwrap().contains("扫码 PASS"));
    let lines: Vec<String> = std::fs::read_to_string(&audit)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(lines.len(), 1);
    let ev: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(ev["result"], "allow");
    assert_eq!(ev["actor"], "op-07");
    assert_eq!(ev["role"], "test");
    assert_eq!(ev["action"], "test");
    assert_eq!(ev["target"], "RK3A0001");
    assert_eq!(ev["station"], "ft-01");
    assert_eq!(rr3_dispatch(&ok).unwrap_err().code, "usage");
    let lines: Vec<String> = std::fs::read_to_string(&audit)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(lines.len(), 2);
    let deny: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
    assert_eq!(deny["result"], "deny");
    assert!(deny["reason"].as_str().unwrap().contains("重复扫码"));
    let bad_actor = scan_args(
        &cfg,
        &ledger,
        &["--audit", &audit_s, "--actor", "bad actor"],
    );
    assert_eq!(rr3_dispatch(&bad_actor).unwrap_err().code, "usage");
    let verify: Vec<String> = vec![
        "audit".into(),
        "verify".into(),
        "--ledger".into(),
        audit_s.clone(),
        "--json".into(),
    ];
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&verify).unwrap()).unwrap();
    assert_eq!(v["total"], 2);
    assert_eq!(v["deny"], 1);
}

mod aging;
mod args;
mod audit;
mod backup;
mod batch;
mod batch_list;
mod drill;
mod factory;
mod label;
mod ledger;
mod pack;
mod prod;
mod provision;
mod rma;
mod rma_flow;
mod stats;
mod unit;
mod upgrade;

/// 配置路径为非普通文件（FIFO）须立即拒，不得阻塞工位工具读面。
#[cfg(unix)]
#[test]
fn fifo_config_rejected() {
    let dir = rr3_tmp("fifocfg");
    let p = dir.join("station.toml");
    let ok = std::process::Command::new("mkfifo")
        .arg(&p)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return;
    }
    let argv: Vec<String> = vec![
        "station".into(),
        "check".into(),
        "--config".into(),
        p.to_string_lossy().into_owned(),
    ];
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(rr3_dispatch(&argv));
    });
    let got = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("FIFO 配置不得阻塞读取");
    let e = got.expect_err("FIFO 必须拒读");
    assert_eq!(e.code, "io", "{e:?}");
    assert!(e.msg.contains("不是普通文件"), "{e:?}");
}
