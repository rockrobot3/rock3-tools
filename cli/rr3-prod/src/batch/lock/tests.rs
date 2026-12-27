// SPDX-License-Identifier: Apache-2.0
//! 批量状态锁单测（文件头：本文件只放测试，生产面在 `../lock.rs`）。

use super::*;

fn rr3_lock_tmp() -> PathBuf {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("rr3-hb-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn rr3_set_old(path: &Path) -> u64 {
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(946_684_800);
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    946_684_800
}

#[test]
fn host_env_bad_named() {
    use std::ffi::OsString;
    assert!(rr3_host_env(None).unwrap().is_none());
    assert_eq!(
        rr3_host_env(Some(OsString::from("  box-1 ")))
            .unwrap()
            .as_deref(),
        Some("box-1")
    );
    assert!(rr3_host_env(Some(OsString::from("  "))).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let e = rr3_host_env(Some(OsString::from_vec(vec![0xff]))).unwrap_err();
        assert!(
            e.msg.contains("HOSTNAME") && e.msg.contains("非 UTF-8"),
            "{}",
            e.msg
        );
    }
}

/// 锁档读口形制门（S49-459）：符号链接不得跟随读，正例照常解析。
#[cfg(unix)]
#[test]
fn lock_read_symlink_rej() {
    let dir = rr3_lock_tmp();
    let real = dir.join("real.lock");
    let doc = rr3_lock_doc().unwrap();
    std::fs::write(&real, format!("{}\n", serde_json::to_string(&doc).unwrap())).unwrap();
    let link = dir.join("link.lock");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(rr3_lock_read(&link).is_none(), "符号链接锁档必须拒读");
    assert!(rr3_lock_read(&real).is_some());
}

#[test]
fn heartbeat_stops_on_foreign_lock() {
    let dir = rr3_lock_tmp();
    let path = dir.join("s.lock");
    let mine = rr3_lock_doc().unwrap();
    std::fs::write(
        &path,
        format!("{}\n", serde_json::to_string(&mine).unwrap()),
    )
    .unwrap();
    let old = rr3_set_old(&path);
    let (tx, jh) = rr3_hb_start(path.clone(), mine, Duration::from_millis(20));
    std::thread::sleep(Duration::from_millis(100));
    assert!(rr3_lock_mtime(&path) > old + 100, "持锁心跳须刷新 mtime");
    let foreign = LockDoc {
        schema: RR3_BATCH_LOCK_SCHEMA.to_string(),
        pid: 999_999,
        host: "other-host".to_string(),
        unix: 1,
    };
    std::fs::write(
        &path,
        format!("{}\n", serde_json::to_string(&foreign).unwrap()),
    )
    .unwrap();
    let old2 = rr3_set_old(&path);
    std::thread::sleep(Duration::from_millis(100));
    let _ = tx.send(());
    let _ = jh.join();
    assert_eq!(rr3_lock_mtime(&path), old2, "锁被他人接管后心跳须停手");
    let _ = std::fs::remove_dir_all(&dir);
}

/// N-29：心跳失败计数策略——单次失败累加不弃租、成功清零、连续达阈值才停手。
#[test]
fn heartbeat_fail_threshold_policy() {
    assert_eq!(rr3_hb_step(0, true), 0, "成功清零");
    assert_eq!(rr3_hb_step(0, false), 1, "首次失败累加（不弃租）");
    assert_eq!(rr3_hb_step(1, false), 2);
    assert_eq!(rr3_hb_step(2, true), 0, "抖动后恢复清零");
    let last = rr3_hb_step(2, false);
    assert_eq!(last, 3, "连续三次失败达阈值");
    assert!(last >= super::hb::RR3_HB_FAIL_MAX, "阈值停手判据");
}

/// N-29：持锁进程提交前复核——锁被接管后拒写并落审计 `batch_lock_lost`。
#[test]
fn verify_refuses_after_lock_lost() {
    let dir = rr3_lock_tmp();
    let state = dir.join("batch-state.json").to_string_lossy().to_string();
    let lock = rr3_batch_lock(&state).unwrap();
    lock.rr3_verify(&state).expect("持锁期间提交应放行");
    let foreign = LockDoc {
        schema: RR3_BATCH_LOCK_SCHEMA.to_string(),
        pid: 999_999,
        host: "other-host".to_string(),
        unix: 1,
    };
    let lock_path = PathBuf::from(format!("{state}.lock"));
    std::fs::write(
        &lock_path,
        format!("{}\n", serde_json::to_string(&foreign).unwrap()),
    )
    .unwrap();
    let e = lock.rr3_verify(&state).unwrap_err();
    assert!(e.msg.contains("拒绝写入"), "{}", e.msg);
    let audit = std::fs::read_to_string(format!("{state}.audit.jsonl")).unwrap();
    assert!(audit.contains("batch_lock_lost"), "失锁须落审计: {audit}");
    drop(lock);
    assert!(lock_path.exists(), "失锁后 Drop 不得误删他人锁");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn takeover_kept_when_retry_sees_live_lock() {
    let dir = rr3_lock_tmp();
    let path = dir.join("s.lock");
    let dead = LockDoc {
        schema: RR3_BATCH_LOCK_SCHEMA.to_string(),
        pid: u32::MAX,
        host: rr3_batch_host().unwrap(),
        unix: 1,
    };
    std::fs::write(
        &path,
        format!("{}\n", serde_json::to_string(&dead).unwrap()),
    )
    .unwrap();
    let mine = rr3_lock_doc().unwrap();
    let mut stolen = None;
    assert!(rr3_lock_attempt(&path, &mine, &mut stolen)
        .unwrap()
        .is_none());
    assert_eq!(stolen.as_ref().map(|d| d.pid), Some(u32::MAX));
    let live = rr3_lock_doc().unwrap();
    std::fs::write(
        &path,
        format!("{}\n", serde_json::to_string(&live).unwrap()),
    )
    .unwrap();
    assert!(rr3_lock_attempt(&path, &mine, &mut stolen)
        .unwrap()
        .is_none());
    assert_eq!(
        stolen.as_ref().map(|d| d.pid),
        Some(u32::MAX),
        "重试见活锁不得抹掉已发生的接管审计"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
