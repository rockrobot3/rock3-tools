// SPDX-License-Identifier: Apache-2.0
//! 板侧日志环存储适配（U25）：NVS 16 槽有界环，掉电/重启后可读。
//!
//! 纯逻辑（容量/轮转/截断/编解码）在 `rr_periph_proto::log_ring`；本件只做 NVS
//! 读写与快照读取。启动横幅/ready/失败/halt 标记走纯 UART，不经过本环，故本环
//! 写入失败不影响启动兜底，也不把标记行纳入持久环。

use std::ffi::CString;
use std::sync::{Mutex, Once};

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_flash_init, nvs_get_blob, nvs_handle_t, nvs_open,
    nvs_open_mode_t_NVS_READONLY, nvs_open_mode_t_NVS_READWRITE, nvs_set_blob, ESP_OK,
};
use rr_periph_proto::{rr3_slot_get, rr3_slot_put, Rr3LogRing, RR3_RING_LINE_MAX, RR3_RING_SLOTS};

const RING_NS: &str = "rr3log";
const SLOT_BUF: usize = RR3_RING_LINE_MAX + 6;

static INIT: Once = Once::new();
static RING: Mutex<Option<Rr3LogRing>> = Mutex::new(None);

fn rr3_key(idx: usize) -> Option<CString> {
    CString::new(format!("s{idx:02}")).ok()
}

fn rr3_nvs_ready() {
    INIT.call_once(|| {
        // SAFETY：nvs_flash_init 是 IDF 的一次性初始化，幂等；失败仅使本环降级为
        // 内存态，不影响启动与既有 NVS 消费者。
        let _ = unsafe { nvs_flash_init() };
    });
}

fn rr3_ring_load() -> Rr3LogRing {
    let mut ring = Rr3LogRing::rr3_new(RR3_RING_SLOTS);
    let Some(cns) = CString::new(RING_NS).ok() else {
        return ring;
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 本地零初始化，ns 活到调用结束；open 成功才读句柄。
    let open = unsafe { nvs_open(cns.as_ptr(), nvs_open_mode_t_NVS_READONLY, &mut h) };
    if open != ESP_OK {
        return ring;
    }
    for idx in 0..RR3_RING_SLOTS {
        let Some(k) = rr3_key(idx) else { continue };
        let mut buf = [0u8; SLOT_BUF];
        let mut len = buf.len();
        // SAFETY：h 有效，k 为 NUL 结尾 C 串，buf/len 指向有效缓冲。
        let r = unsafe { nvs_get_blob(h, k.as_ptr(), buf.as_mut_ptr().cast(), &mut len) };
        if r != ESP_OK || len > SLOT_BUF {
            continue;
        }
        if let Some(slot) = rr3_slot_get(&buf[..len]) {
            ring.rr3_put(slot);
        }
    }
    // SAFETY：h 来自成功 open，此处成对关闭。
    unsafe { nvs_close(h) };
    ring
}

fn rr3_nvs_put(idx: usize, blob: &[u8]) {
    let Some(cns) = CString::new(RING_NS).ok() else {
        return;
    };
    let Some(k) = rr3_key(idx) else { return };
    let mut h: nvs_handle_t = 0;
    // SAFETY：同 rr3_ring_load；写失败静默降级，绝不递归打日志。
    if unsafe { nvs_open(cns.as_ptr(), nvs_open_mode_t_NVS_READWRITE, &mut h) } != ESP_OK {
        return;
    }
    let w = unsafe { nvs_set_blob(h, k.as_ptr(), blob.as_ptr().cast(), blob.len()) };
    if w == ESP_OK {
        let _ = unsafe { nvs_commit(h) };
    }
    // SAFETY：h 来自成功 open，此处成对关闭。
    unsafe { nvs_close(h) };
}

/// 运行期日志落到持久环：序号递增、槽位轮转、行已由 facade 脱敏。
pub(crate) fn rr3_log_ring_add(line: &str) {
    rr3_nvs_ready();
    let Ok(mut guard) = RING.lock() else { return };
    let ring = guard.get_or_insert_with(rr3_ring_load);
    let seq = ring.rr3_next_seq();
    let _ = ring.rr3_push(seq, line);
    let idx = seq as usize % ring.rr3_cap();
    let blob = rr3_slot_put(seq, line);
    rr3_nvs_put(idx, &blob);
}

/// 持久环快照（旧 → 新）：供 `LOG` 运维命令读取上次启动与本次已落盘的日志。
pub(crate) fn rr3_ring_lines() -> Vec<String> {
    rr3_nvs_ready();
    let Ok(mut guard) = RING.lock() else {
        return Vec::new();
    };
    let ring = guard.get_or_insert_with(rr3_ring_load);
    ring.rr3_snapshot()
}
