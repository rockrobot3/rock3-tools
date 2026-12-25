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
    assert_eq!(
        ev_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        "a_done"
    );
    assert_eq!(
        ev_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        "b_locked"
    );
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
