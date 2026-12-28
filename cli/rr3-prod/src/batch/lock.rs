// SPDX-License-Identifier: Apache-2.0
//! 批量状态锁（N-14）：锁文件写 {pid,host,unix}，持锁期周期刷新心跳；
//! 领取侧按“同机 pid 不在世或心跳超租约”自动接管并落审计 `batch_lock_stolen`；
//! `batch unlock --force --confirm <state>` 为人工逃生门。

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};

mod hb;
use hb::rr3_hb_start;
#[cfg(test)]
use hb::rr3_hb_step;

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

impl BatchLock {
    /// 关键提交前复核锁归属（N-29）：失锁拒写并落审计 `batch_lock_lost`。
    pub(crate) fn rr3_verify(&self, state: &str) -> Result<(), Rr3Err> {
        if rr3_lock_ours(&self.path, &self.doc) {
            return Ok(());
        }
        let prev = rr3_lock_read(&self.path);
        let _ = rr3_batch_audit(state, "batch_lock_lost", prev.as_ref());
        Err(rr3_err(
            "io",
            format!("批量锁已丢失（被接管/清除），拒绝写入 {state}（须重新领取）"),
        ))
    }
}

fn rr3_batch_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 主机身份环境裁决（单一读点）：未设 → `Ok(None)`；空/空白或非 UTF-8 →
/// 点名拒（不静默回落 /etc/hostname 猜主机身份，防锁归属判错）。
fn rr3_host_env(raw: Option<OsString>) -> Result<Option<String>, Rr3Err> {
    let Some(os) = raw else {
        return Ok(None);
    };
    let Some(s) = os.to_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(rr3_err(
            "usage",
            "环境变量 HOSTNAME 已设置但为空或非 UTF-8（拒绝回落 /etc/hostname 猜主机身份）",
        ));
    };
    Ok(Some(s.to_string()))
}

/// 主机身份文件回落：`/etc/hostname` 为空/不可读即拒（不用 "unknown" 占位——
/// 跨机同名会让接管判定把别机的锁误当同机死 pid 立即抢走）。
fn rr3_host_file() -> Result<String, Rr3Err> {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            rr3_err(
                "io",
                "主机身份不可判定：HOSTNAME 未设且 /etc/hostname 为空/不可读",
            )
        })
}

pub(crate) fn rr3_batch_host() -> Result<String, Rr3Err> {
    let Some(host) = rr3_host_env(std::env::var_os("HOSTNAME"))? else {
        return rr3_host_file();
    };
    Ok(host)
}

fn rr3_lock_doc() -> Result<LockDoc, Rr3Err> {
    Ok(LockDoc {
        schema: RR3_BATCH_LOCK_SCHEMA.to_string(),
        pid: std::process::id(),
        host: rr3_batch_host()?,
        unix: rr3_batch_now(),
    })
}

fn rr3_lock_parse(text: &str) -> Option<LockDoc> {
    let doc: LockDoc = serde_json::from_str(text).ok()?;
    let ok = doc.schema == RR3_BATCH_LOCK_SCHEMA && doc.pid > 0 && !doc.host.is_empty();
    ok.then_some(doc)
}

/// 锁档形制门（S49-459）：`O_NOFOLLOW|O_NONBLOCK` + 普通文件判，防符号链接读穿/FIFO 阻塞。
pub(crate) fn rr3_lock_open(path: &Path, write: bool) -> Option<std::fs::File> {
    let mut opt = std::fs::OpenOptions::new();
    opt.read(true);
    if write {
        opt.write(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = opt.open(path).ok()?;
    f.metadata().ok()?.is_file().then_some(f)
}

/// 锁档文本整读封顶 64 KiB（S49-459）：异常膨胀/异形件不整读入内存。
pub(crate) fn rr3_lock_text(f: &mut std::fs::File) -> Option<String> {
    use std::io::Read;
    const CAP: u64 = 64 * 1024;
    let mut buf = Vec::new();
    (&mut *f).take(CAP + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > CAP {
        return None;
    }
    String::from_utf8(buf).ok()
}

fn rr3_lock_read(path: &Path) -> Option<LockDoc> {
    let mut f = rr3_lock_open(path, false)?;
    rr3_lock_parse(&rr3_lock_text(&mut f)?)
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

fn rr3_lock_stale(path: &Path, doc: &LockDoc, now: u64) -> Result<bool, Rr3Err> {
    let same_host = doc.host == rr3_batch_host()?;
    let dead = same_host && !rr3_pid_alive(doc.pid);
    let hb_age = now.saturating_sub(rr3_lock_mtime(path));
    Ok(dead || hb_age > RR3_BATCH_LEASE_SECS)
}

fn rr3_lock_dir(path: &Path, state: &str) -> Result<(), Rr3Err> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let Some(parent) = parent else {
        return Ok(());
    };
    std::fs::create_dir_all(parent)
        .map_err(|e| rr3_err("io", format!("创建批量锁目录失败 {state}: {e}")))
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

fn rr3_lock_takeover(path: &Path) -> Result<Option<LockDoc>, Rr3Err> {
    let Some(doc) = rr3_lock_read(path) else {
        return Ok(None);
    };
    if !rr3_lock_stale(path, &doc, rr3_batch_now())? {
        return Ok(None);
    }
    let seq = RR3_LOCK_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = PathBuf::from(format!(
        "{}.stale.{}.{seq}",
        path.display(),
        std::process::id()
    ));
    if std::fs::rename(path, &tmp).is_err() {
        return Ok(None);
    }
    if !rr3_lock_ours(&tmp, &doc) {
        if !path.exists() {
            let _ = std::fs::rename(&tmp, path);
        }
        return Ok(None);
    }
    let _ = std::fs::remove_file(&tmp);
    Ok(Some(doc))
}

fn rr3_batch_audit(state: &str, event: &str, prev: Option<&LockDoc>) -> Result<(), Rr3Err> {
    let ledger = format!("{state}.audit.jsonl");
    let line = json!({
        "schema": "rock3.batch.audit.v1",
        "ts": rr3_batch_now(),
        "event": event,
        "state": state,
        "pid": std::process::id(),
        "host": rr3_batch_host()?,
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
    let e = match rr3_lock_create(path, doc) {
        Ok(lock) => return Ok(Some(lock)),
        Err(e) => e,
    };
    if e.kind() != std::io::ErrorKind::AlreadyExists {
        return Err(rr3_err(
            "io",
            format!("创建批量锁失败 {}: {e}", path.display()),
        ));
    }
    if let Some(prev) = rr3_lock_takeover(path)? {
        *stolen = Some(prev);
    }
    Ok(None)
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

fn rr3_stolen_audit(state: &str, stolen: &mut Option<LockDoc>) -> Result<(), Rr3Err> {
    if let Some(prev) = stolen.take() {
        rr3_batch_audit(state, "batch_lock_stolen", Some(&prev))?;
    }
    Ok(())
}

pub(crate) fn rr3_batch_lock(state: &str) -> Result<BatchLock, Rr3Err> {
    let path = PathBuf::from(format!("{state}.lock"));
    rr3_lock_dir(&path, state)?;
    let doc = rr3_lock_doc()?;
    let mut stolen: Option<LockDoc> = None;
    for _ in 0..5 {
        let Some(lock) = rr3_lock_attempt(&path, &doc, &mut stolen)? else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        rr3_stolen_audit(state, &mut stolen)?;
        return Ok(lock);
    }
    rr3_stolen_audit(state, &mut stolen)?;
    Err(rr3_lock_busy(&path))
}

fn rr3_unlock_rm(path: &Path) -> Result<bool, Rr3Err> {
    let Err(e) = std::fs::remove_file(path) else {
        return Ok(true);
    };
    if e.kind() == std::io::ErrorKind::NotFound {
        return Ok(false);
    }
    Err(rr3_err(
        "io",
        format!("删除批量锁失败 {}: {e}", path.display()),
    ))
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
mod tests;
