// SPDX-License-Identifier: Apache-2.0
//! 批量锁心跳线程（N-29 批1830 自 `lock.rs` 拆出）：单 fd 形制门读锁档核归属
//! 再刷 mtime；连续失败达 `RR3_HB_FAIL_MAX` 才停手并告警——单次失败（短暂
//! 权限/IO 抖动）不放弃续租也不延长租约，继续重试；停手后租约到期可被接管。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use super::{rr3_lock_parse, LockDoc};

/// 心跳连续失败阈值：达阈值才停手（单次失败保留重试，失败期间不刷 mtime 不续租）。
pub(crate) const RR3_HB_FAIL_MAX: u32 = 3;

/// 心跳刷新（单 fd 形制门）：同句柄读锁档、核对归属、再刷 mtime，消除
/// 「先按路径核归属、再按路径 open 刷时戳」之间被他人接管的 TOCTOU 窗。
fn rr3_hb_touch(path: &Path, doc: &LockDoc) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
    else {
        return false;
    };
    if f.seek(SeekFrom::Start(0)).is_err() {
        return false;
    }
    let mut text = String::new();
    if f.read_to_string(&mut text).is_err() {
        return false;
    }
    let Some(ours) = rr3_lock_parse(&text) else {
        return false;
    };
    if ours.pid != doc.pid || ours.host != doc.host || ours.unix != doc.unix {
        return false;
    }
    f.set_modified(SystemTime::now()).is_ok()
}

/// 心跳失败计数推进：成功清零；失败累加（达 `RR3_HB_FAIL_MAX` 由调用方停手）。
pub(crate) fn rr3_hb_step(fails: u32, touched: bool) -> u32 {
    if touched {
        0
    } else {
        fails + 1
    }
}

pub(crate) fn rr3_hb_start(
    path: PathBuf,
    doc: LockDoc,
    hb: Duration,
) -> (Sender<()>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<()>();
    let jh = std::thread::spawn(move || {
        let mut fails = 0u32;
        while let Err(RecvTimeoutError::Timeout) = rx.recv_timeout(hb) {
            let touched = rr3_hb_touch(&path, &doc);
            fails = rr3_hb_step(fails, touched);
            if touched {
                continue;
            }
            eprintln!(
                "批量锁心跳失败 {fails}/{RR3_HB_FAIL_MAX}: {}",
                path.display()
            );
            if fails >= RR3_HB_FAIL_MAX {
                eprintln!(
                    "批量锁心跳连续失败达阈值，停止续租（租约到期后可被接管）: {}",
                    path.display()
                );
                break;
            }
        }
    });
    (tx, jh)
}
