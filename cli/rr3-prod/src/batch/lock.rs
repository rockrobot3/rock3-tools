// SPDX-License-Identifier: Apache-2.0
//! 批量状态锁（N-14）：锁文件写 {pid,host,unix}，持锁期周期刷新心跳；
//! 领取侧按“同机 pid 不在世或心跳超租约”自动接管并落审计 `batch_lock_stolen`；
//! `batch unlock --force --confirm <state>` 为人工逃生门。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};

pub(crate) const RR3_BATCH_LOCK_SCHEMA: &str = "rock3.batchlock.v1";
pub(crate) const RR3_BATCH_LEASE_SECS: u64 = 30;
const RR3_BATCH_HB_MS: u64 = 5_000;
static RR3_LOCK_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LockDoc {
    schema: String,
    pid: u32,
    host: String,
    unix: u64,
}

pub(crate) struct BatchLock {
    path: PathBuf,
    doc: LockDoc,
    stop: Option<Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl Drop for BatchLock {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(jh) = self.join.take() {
            let _ = jh.join();
        }
        if rr3_lock_ours(&self.path, &self.doc) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn rr3_batch_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn rr3_batch_host() -> String {
    let env = std::env::var("HOSTNAME").unwrap_or_default();
    if !env.trim().is_empty() {
        return env.trim().to_string();
    }
    std::fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

fn rr3_lock_doc() -> LockDoc {
    LockDoc {
        schema: RR3_BATCH_LOCK_SCHEMA.to_string(),
        pid: std::process::id(),
        host: rr3_batch_host(),
        unix: rr3_batch_now(),
    }
}

fn rr3_lock_read(path: &Path) -> Option<LockDoc> {
    let text = std::fs::read_to_string(path).ok()?;
    let doc: LockDoc = serde_json::from_str(&text).ok()?;
    let ok = doc.schema == RR3_BATCH_LOCK_SCHEMA && doc.pid > 0 && !doc.host.is_empty();
    ok.then_some(doc)
}

fn rr3_lock_ours(path: &Path, mine: &LockDoc) -> bool {
    rr3_lock_read(path)
        .is_some_and(|d| d.pid == mine.pid && d.host == mine.host && d.unix == mine.unix)
}

fn rr3_lock_mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or_else(rr3_batch_now)
}

fn rr3_pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn rr3_lock_stale(path: &Path, doc: &LockDoc, now: u64) -> bool {
    let same_host = doc.host == rr3_batch_host();
    let dead = same_host && !rr3_pid_alive(doc.pid);
    let hb_age = now.saturating_sub(rr3_lock_mtime(path));
    dead || hb_age > RR3_BATCH_LEASE_SECS
}

fn rr3_lock_dir(path: &Path, state: &str) -> Result<(), Rr3Err> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let made = parent.map(std::fs::create_dir_all).transpose();
    match made {
        Ok(_) => Ok(()),
        Err(e) => Err(rr3_err("io", format!("创建批量锁目录失败 {state}: {e}"))),
    }
}

fn rr3_lock_create(path: &Path, doc: &LockDoc) -> std::io::Result<BatchLock> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let body = format!("{}\n", serde_json::to_string(doc).unwrap_or_default());
    if let Err(e) = f.write_all(body.as_bytes()).and_then(|_| f.sync_all()) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    let (stop, join) = rr3_hb_start(
        path.to_path_buf(),
        doc.clone(),
        Duration::from_millis(RR3_BATCH_HB_MS),
    );
    Ok(BatchLock {
        path: path.to_path_buf(),
        doc: doc.clone(),
        stop: Some(stop),
        join: Some(join),
    })
}

fn rr3_hb_start(path: PathBuf, doc: LockDoc, hb: Duration) -> (Sender<()>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<()>();
    let jh = std::thread::spawn(move || {
        while let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(hb) {
            if !rr3_lock_ours(&path, &doc) {
                break;
            }
            let Ok(f) = std::fs::OpenOptions::new().write(true).open(&path) else {
                break;
            };
            if f.set_modified(SystemTime::now()).is_err() {
                break;
            }
        }
    });
    (tx, jh)
}

fn rr3_lock_takeover(path: &Path) -> Option<LockDoc> {
    let doc = rr3_lock_read(path)?;
    if !rr3_lock_stale(path, &doc, rr3_batch_now()) {
        return None;
    }
    let seq = RR3_LOCK_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = PathBuf::from(format!(
        "{}.stale.{}.{seq}",
        path.display(),
        std::process::id()
    ));
    std::fs::rename(path, &tmp).ok()?;
    if !rr3_lock_ours(&tmp, &doc) {
        if !path.exists() {
            let _ = std::fs::rename(&tmp, path);
        }
        return None;
    }
    let _ = std::fs::remove_file(&tmp);
    Some(doc)
}

fn rr3_batch_audit(state: &str, event: &str, prev: Option<&LockDoc>) -> Result<(), Rr3Err> {
    let ledger = format!("{state}.audit.jsonl");
    let line = json!({
        "schema": "rock3.batch.audit.v1",
        "ts": rr3_batch_now(),
        "event": event,
        "state": state,
        "pid": std::process::id(),
        "host": rr3_batch_host(),
        "prev": prev,
    })
    .to_string();
    crate::scan::rr3_append_line(&ledger, &line)
}

fn rr3_lock_attempt(
    path: &Path,
    doc: &LockDoc,
    stolen: &mut Option<LockDoc>,
) -> Result<Option<BatchLock>, Rr3Err> {
    match rr3_lock_create(path, doc) {
        Ok(lock) => Ok(Some(lock)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if let Some(prev) = rr3_lock_takeover(path) {
                *stolen = Some(prev);
            }
            Ok(None)
        }
        Err(e) => Err(rr3_err(
            "io",
            format!("创建批量锁失败 {}: {e}", path.display()),
        )),
    }
}

fn rr3_lock_busy(path: &Path) -> Rr3Err {
    let holder = rr3_lock_read(path)
        .map(|d| format!("pid={} host={}", d.pid, d.host))
        .unwrap_or_else(|| "内容不可解析".to_string());
    rr3_err(
        "io",
        format!(
            "批量状态被占用（锁未释放）{}: 持有者 {holder}（人工逃生门 batch unlock --force --confirm <state>）",
            path.display()
        ),
    )
}

pub(crate) fn rr3_batch_lock(state: &str) -> Result<BatchLock, Rr3Err> {
    let path = PathBuf::from(format!("{state}.lock"));
    rr3_lock_dir(&path, state)?;
    let doc = rr3_lock_doc();
    let mut stolen: Option<LockDoc> = None;
    for _ in 0..5 {
        if let Some(lock) = rr3_lock_attempt(&path, &doc, &mut stolen)? {
            if let Some(prev) = stolen.take() {
                rr3_batch_audit(state, "batch_lock_stolen", Some(&prev))?;
            }
            return Ok(lock);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(rr3_lock_busy(&path))
}

fn rr3_unlock_rm(path: &Path) -> Result<bool, Rr3Err> {
    match std::fs::remove_file(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(rr3_err(
            "io",
            format!("删除批量锁失败 {}: {e}", path.display()),
        )),
    }
}

fn rr3_unlock_reply(rest: &[String], state: &str, path: &Path, removed: bool) -> String {
    if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "batch", "unlocked": removed, "state": state}).to_string()
    } else if removed {
        format!("批量解锁 PASS: 已清除 {}（人工逃生门）", path.display())
    } else {
        format!("批量解锁 PASS: 无锁文件 {}", path.display())
    }
}

pub(crate) fn rr3_batch_unlock(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(state) = rr3_req(rest, "--state") else {
        return Err(rr3_err("usage", "缺少 --state"));
    };
    let Some(confirm) = rr3_req(rest, "--confirm") else {
        return Err(rr3_err("usage", "缺少 --confirm <state>"));
    };
    let forced = rest.iter().any(|a| a == "--force");
    if !forced || confirm != state {
        return Err(rr3_err(
            "usage",
            "batch unlock 须 --force 且 --confirm 与 --state 完全一致（人工逃生门）",
        ));
    }
    let path = PathBuf::from(format!("{state}.lock"));
    let prev = rr3_lock_read(&path);
    let removed = rr3_unlock_rm(&path)?;
    if removed {
        rr3_batch_audit(state, "batch_lock_forced", prev.as_ref())?;
    }
    Ok(rr3_unlock_reply(rest, state, &path, removed))
}

#[cfg(test)]
mod tests {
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
    fn heartbeat_stops_on_foreign_lock() {
        let dir = rr3_lock_tmp();
        let path = dir.join("s.lock");
        let mine = rr3_lock_doc();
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
}
