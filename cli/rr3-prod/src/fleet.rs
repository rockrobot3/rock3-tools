// SPDX-License-Identifier: Apache-2.0
//! 车队清单导出（S48-1）：履历库 JSONL → `prod/fleet.schema.json` 清单。

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

use crate::args::{rr3_err, rr3_now, Rr3Err};
use crate::unit::{self, UnitRec};

static RR3_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub(crate) struct Rr3LedgerLock {
    #[cfg_attr(not(unix), allow(dead_code))]
    f: std::fs::File,
}

impl Drop for Rr3LedgerLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // SAFETY: f 为持锁的普通文件，drop 时 fd 仍有效，解锁失败无副作用。
            unsafe {
                libc::flock(self.f.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

#[cfg(unix)]
fn rr3_lock_try(f: &std::fs::File) -> std::io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    // SAFETY: f 为有效文件描述符，非阻塞 flock 不持有无效内存。
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(true);
    }
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(false)
    } else {
        Err(e)
    }
}

fn rr3_lock_open(lockp: &str) -> Result<std::fs::File, Rr3Err> {
    let parent = std::path::Path::new(lockp)
        .parent()
        .filter(|d| !d.as_os_str().is_empty());
    if let Err(e) = parent.map_or(Ok(()), std::fs::create_dir_all) {
        return Err(rr3_err("io", format!("创建台账锁目录失败 {lockp}: {e}")));
    }
    let mut opt = std::fs::OpenOptions::new();
    opt.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW);
    }
    opt.open(lockp)
        .map_err(|e| rr3_err("io", format!("打开台账锁失败 {lockp}: {e}")))
}

#[cfg(unix)]
fn rr3_lock_wait(f: &std::fs::File, lockp: &str) -> Result<(), Rr3Err> {
    let t0 = std::time::Instant::now();
    while !rr3_lock_try(f)
        .map_err(|e| rr3_err("io", format!("台账加锁失败 {lockp}: {e}")))?
    {
        if t0.elapsed() >= std::time::Duration::from_secs(5) {
            return Err(rr3_err(
                "io",
                format!(
                    "台账被占用超时（5s）: {lockp}；确认是否有其他 rr3-prod 进程卡住后重试"
                ),
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

pub(crate) fn rr3_ledger_lock(path: &str) -> Result<Rr3LedgerLock, Rr3Err> {
    let lockp = format!("{path}.lock");
    let f = rr3_lock_open(&lockp)?;
    #[cfg(unix)]
    rr3_lock_wait(&f, &lockp)?;
    Ok(Rr3LedgerLock { f })
}

pub(crate) fn rr3_ledger_read<T>(
    path: &str,
    read: impl FnOnce(&str) -> Result<T, Rr3Err>,
) -> Result<T, Rr3Err> {
    let _lk = rr3_ledger_lock(path)?;
    read(path)
}

pub(crate) fn rr3_open_new(tmp: &str) -> std::io::Result<std::fs::File> {
    let _ = std::fs::remove_file(tmp);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
}

pub(crate) fn rr3_write_atomic(path: &str, doc: &str) -> Result<(), Rr3Err> {
    let p = std::path::Path::new(path);
    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| rr3_err("io", format!("创建清单目录失败 {path}: {e}")))?;
    }
    let seq = RR3_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = format!("{path}.{}.{seq}.tmp", std::process::id());
    let res = rr3_open_new(&tmp)
        .and_then(|mut f| f.write_all(doc.as_bytes()).and_then(|_| f.sync_all()))
        .and_then(|_| std::fs::rename(&tmp, path));
    res.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        rr3_err("io", format!("原子写入失败 {path}: {e}"))
    })
    .map(|()| rr3_sync_parent(path))
}

/// 父目录 fsync：rename 或新建条目后只刷文件不刷目录项，掉电可能回旧态或丢新条目
/// （与 rr-ipc persist 同一落盘纪律；本工具独立工程不引 rr-ipc 故就地实现）。
pub(crate) fn rr3_sync_parent(path: &str) {
    let parent = std::path::Path::new(path)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let _ = std::fs::File::open(parent).and_then(|d| d.sync_all());
}

fn rr3_fleet_entries(path: &str) -> Result<Vec<UnitRec>, Rr3Err> {
    let mut out = unit::rr3_unit_load(path)?;
    if out.is_empty() {
        return Err(rr3_err("config", "履历库为空，无法导出车队清单"));
    }
    out.sort_by(|a, b| a.sn.cmp(&b.sn));
    Ok(out)
}

fn rr3_fleet_build(records: &[UnitRec]) -> String {
    let entries: Vec<Value> = records
        .iter()
        .map(|r| {
            json!({
                "sn": &r.sn, "sku": &r.sku, "hw_rev": &r.hw_rev,
                "firmware_version": &r.firmware_version, "channel": &r.channel,
                "status": &r.status, "last_seen_unix": r.updated_unix,
                "batch": &r.batch, "work_order": &r.work_order,
            })
        })
        .collect();
    let now = rr3_now();
    json!({
        "schema": "rock3.fleet.v1", "generated_unix": now, "entries": entries,
    })
    .to_string()
}

fn rr3_fleet_export(records_path: &str, out_path: &str) -> Result<String, Rr3Err> {
    let recs = rr3_ledger_read(records_path, rr3_fleet_entries)?;
    let doc = rr3_fleet_build(&recs);
    rr3_write_atomic(out_path, &doc)?;
    Ok(doc)
}

/// `fleet export --records <jsonl> --out <json> [--json]`
pub fn rr3_fleet_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("export") {
        return Err(rr3_err("usage", "fleet 仅支持 export"));
    }
    let rest = &argv[2..];
    let Some(records) = crate::args::rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(out) = crate::args::rr3_req(rest, "--out") else {
        return Err(rr3_err("usage", "缺少 --out"));
    };
    let doc = rr3_fleet_export(records, out)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "fleet", "out": out, "bytes": doc.len()}).to_string()
    } else {
        format!("车队清单 PASS: out={out} bytes={}", doc.len())
    })
}
