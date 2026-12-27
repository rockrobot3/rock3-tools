// SPDX-License-Identifier: Apache-2.0
//! 台账跨进程互斥锁测试（S49-134）：互斥、释放、符号链接拒与并发查重。

use std::sync::mpsc;
use std::time::Duration;

use super::{rr3_station, rr3_tmp};

#[test]
fn ledger_lock_serializes() {
    let dir = rr3_tmp("ledger-serial");
    let path = dir.join("records.jsonl").to_string_lossy().into_owned();
    let (ev_tx, ev_rx) = mpsc::channel::<&'static str>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let p1 = path.clone();
    let tx1 = ev_tx.clone();
    let a = std::thread::spawn(move || {
        let lk = crate::fleet::rr3_ledger_lock(&p1).unwrap();
        tx1.send("a_locked").unwrap();
        go_rx.recv().unwrap();
        drop(lk);
        tx1.send("a_done").unwrap();
    });
    assert_eq!(
        ev_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        "a_locked"
    );
    let p2 = path.clone();
    let tx2 = ev_tx.clone();
    let b = std::thread::spawn(move || {
        let _lk = crate::fleet::rr3_ledger_lock(&p2).unwrap();
        tx2.send("b_locked").unwrap();
    });
    assert!(ev_rx.recv_timeout(Duration::from_millis(150)).is_err());
    go_tx.send(()).unwrap();
    let mut tail = vec![
        ev_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        ev_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
    ];
    tail.sort_unstable();
    assert_eq!(tail, vec!["a_done", "b_locked"]);
    a.join().unwrap();
    b.join().unwrap();
}

#[test]
fn ledger_lock_released() {
    let dir = rr3_tmp("ledger-rel");
    let path = dir.join("a.jsonl").to_string_lossy().into_owned();
    {
        let _lk = crate::fleet::rr3_ledger_lock(&path).unwrap();
    }
    let lk = crate::fleet::rr3_ledger_lock(&path).unwrap();
    drop(lk);
}

#[cfg(unix)]
#[test]
fn ledger_lock_rejects_symlink() {
    let dir = rr3_tmp("ledger-link");
    let path = dir.join("a.jsonl").to_string_lossy().into_owned();
    let target = dir.join("target");
    std::fs::write(&target, "x").unwrap();
    std::os::unix::fs::symlink(&target, format!("{path}.lock")).unwrap();
    let e = crate::fleet::rr3_ledger_lock(&path).unwrap_err();
    assert_eq!(e.code, "io");
    assert!(e.msg.contains("打开台账锁失败"), "{e:?}");
}

#[test]
fn scan_dup_under_lock() {
    let dir = rr3_tmp("ledger-scan");
    let ledger = dir.join("scan.jsonl").to_string_lossy().into_owned();
    let st = rr3_station();
    let (tx, rx) = mpsc::channel();
    let mut hs = Vec::new();
    for _ in 0..4 {
        let l = ledger.clone();
        let s = st.clone();
        let t = tx.clone();
        hs.push(std::thread::spawn(move || {
            let r = crate::scan::rr3_scan_append(&s, "RK3A0001", "test", &l);
            t.send(r.map(|_| ()).map_err(|e| e.code)).unwrap();
        }));
    }
    drop(tx);
    let res: Vec<Result<(), &'static str>> = rx.iter().collect();
    for h in hs {
        h.join().unwrap();
    }
    let ok = res.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ok, 1, "{res:?}");
    let lines = std::fs::read_to_string(&ledger).unwrap().lines().count();
    assert_eq!(lines, 1);
}

fn rr3_args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|x| (*x).to_string()).collect()
}

fn assert_waits(ledger: &str, argv: Vec<String>) {
    let lk = crate::fleet::rr3_ledger_lock(ledger).unwrap();
    let (tx, rx) = mpsc::channel();
    let h = std::thread::spawn(move || {
        tx.send(crate::args::rr3_dispatch(&argv)).unwrap();
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(150)).is_err(),
        "持锁期间读命令不得读台账: {ledger}"
    );
    drop(lk);
    let res = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    h.join().unwrap();
    if let Err(e) = res {
        panic!("放锁后读命令应成功: {} {}", e.code, e.msg);
    }
}

/// 只读台账命令（lookup/label/fleet/rma/provision/test/pack/aging）须与写路径同锁。
#[test]
fn read_cmds_wait_for_ledger_lock() {
    let dir = rr3_tmp("ledger-read");
    let unit = dir.join("unit.jsonl");
    std::fs::write(
        &unit,
        format!(
            "{}\n",
            super::prod::rr3_unit_json("RK3A0001", "pi4b-solo", "active")
        ),
    )
    .unwrap();
    let u = unit.to_string_lossy().into_owned();
    let out = dir.join("out.json").to_string_lossy().into_owned();
    for argv in [
        rr3_args(&["unit", "lookup", "--records", &u, "--sn", "RK3A0001"]),
        rr3_args(&["label", "export", "--records", &u, "--out", &out]),
        rr3_args(&["fleet", "export", "--records", &u, "--out", &out]),
    ] {
        assert_waits(&u, argv);
    }
    let rma = dir.join("rma.jsonl").to_string_lossy().into_owned();
    let add = rr3_args(&[
        "rma",
        "add",
        "--records",
        &rma,
        "--rma-id",
        "RMA-2026-0001",
        "--sn",
        "RK3A0001",
        "--reason",
        "periph_fault",
        "--operator",
        "op-01",
    ]);
    crate::args::rr3_dispatch(&add).unwrap();
    for argv in [
        rr3_args(&[
            "rma",
            "show",
            "--records",
            &rma,
            "--rma-id",
            "RMA-2026-0001",
        ]),
        rr3_args(&["rma", "list", "--records", &rma, "--sn", "RK3A0001"]),
    ] {
        assert_waits(&rma, argv);
    }
    let provs = dir.join("prov.jsonl").to_string_lossy().into_owned();
    let tests = dir.join("tests.jsonl").to_string_lossy().into_owned();
    let prov_f = dir.join("prov.json");
    let test_f = dir.join("test.json");
    std::fs::write(&prov_f, super::pack::PROV).unwrap();
    std::fs::write(&test_f, super::pack::TEST).unwrap();
    let pf = prov_f.to_string_lossy().into_owned();
    let tf = test_f.to_string_lossy().into_owned();
    let add_p = rr3_args(&["provision", "add", "--records", &provs, "--file", &pf]);
    crate::args::rr3_dispatch(&add_p).unwrap();
    let add_t = rr3_args(&["test", "add", "--records", &tests, "--file", &tf]);
    crate::args::rr3_dispatch(&add_t).unwrap();
    for (ledger, argv) in [
        (
            &provs,
            rr3_args(&["provision", "show", "--records", &provs, "--sn", "RK3A0001"]),
        ),
        (
            &provs,
            rr3_args(&[
                "provision",
                "export",
                "--records",
                &provs,
                "--sn",
                "RK3A0001",
                "--out",
                &out,
            ]),
        ),
        (
            &tests,
            rr3_args(&["test", "yield", "--records", &tests, "--provisions", &provs]),
        ),
        (
            &provs,
            rr3_args(&[
                "pack",
                "list",
                "--provisions",
                &provs,
                "--tests",
                &tests,
                "--out",
                &out,
            ]),
        ),
    ] {
        assert_waits(ledger, argv);
    }
    let aging = dir.join("aging.jsonl").to_string_lossy().into_owned();
    let ag_f = dir.join("aging.json");
    std::fs::write(&ag_f, super::aging::AGING_VALID).unwrap();
    let ag = ag_f.to_string_lossy().into_owned();
    let add_a = rr3_args(&["aging", "add", "--records", &aging, "--file", &ag]);
    crate::args::rr3_dispatch(&add_a).unwrap();
    assert_waits(&aging, rr3_args(&["aging", "report", "--records", &aging]));
}
