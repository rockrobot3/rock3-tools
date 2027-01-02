// SPDX-License-Identifier: Apache-2.0
//! 云配置 NVS 存取与事务落盘：单键读写删、快照回滚、模式落定；
//! 键名级点名，值永不出日志/错误。

use std::ffi::CString;

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_erase_key, nvs_get_str, nvs_handle_t, nvs_open,
    nvs_open_mode_t_NVS_READONLY, nvs_open_mode_t_NVS_READWRITE, nvs_set_str, ESP_OK,
};

use super::fields::{Rr3CloudWrite, Rr3LlmMode};
use super::{
    rr3_api_root, K_ASR_MODEL, K_BASE, K_KEY, K_LLM_BASE, K_LLM_KEY, K_LLM_MODEL, K_MODEL,
    K_TTS_BASE, K_TTS_KEY, K_VOICE, MAX_BASE, MAX_KEY,
};
use crate::cred::RR3_CRED_NAMESPACE;
use crate::log::rr3_warn;

/// 键值后端抽象：真板走 NVS，单测走内存注入失败。
pub(super) trait Rr3Kv {
    fn rr3_get(&self, key: &str, max: usize) -> Option<String>;
    fn rr3_set(&mut self, key: &str, val: &str) -> Result<(), i32>;
    fn rr3_del(&mut self, key: &str) -> Result<(), i32>;
}

pub(super) struct Rr3NvsKv;

impl Rr3Kv for Rr3NvsKv {
    fn rr3_get(&self, key: &str, max: usize) -> Option<String> {
        nvs_get(key, max)
    }
    fn rr3_set(&mut self, key: &str, val: &str) -> Result<(), i32> {
        nvs_set(key, val)
    }
    fn rr3_del(&mut self, key: &str) -> Result<(), i32> {
        nvs_del(key)
    }
}

/// 事务操作：置键/删键（键名静态，值只在 RAM/落盘间流动）。
pub(super) enum Rr3Op {
    Set(&'static str, String),
    Del(&'static str),
}

impl Rr3Op {
    fn rr3_key(&self) -> &'static str {
        match self {
            Rr3Op::Set(k, _) | Rr3Op::Del(k) => k,
        }
    }
}

/// 单键读出：缺失/超形/坏 UTF-8 一律 None。
pub(super) fn nvs_get(key: &str, max: usize) -> Option<String> {
    let Ok(ns) = CString::new(RR3_CRED_NAMESPACE) else {
        return None;
    };
    let Ok(k) = CString::new(key) else {
        return None;
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 零初始化；ns/k 活到调用结束；open 失败不解引用 h。
    let opened = unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READONLY, &mut h) } == ESP_OK;
    let mut buf = vec![0u8; max + 1];
    let mut len = buf.len();
    // SAFETY：h 有效；缓冲/长度指针可写；读后成对关闭。
    let read = opened
        && unsafe { nvs_get_str(h, k.as_ptr(), buf.as_mut_ptr() as *mut _, &mut len) } == ESP_OK;
    let _ = opened.then(|| unsafe { nvs_close(h) });
    read.then(|| {
        let end = buf
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(len.min(buf.len()));
        String::from_utf8(buf[..end].to_vec()).ok()
    })
    .flatten()
}

/// 单键写入 + commit（值含 NUL/写失败/commit 失败都回错误码）。
pub(super) fn nvs_set(key: &str, val: &str) -> Result<(), i32> {
    let Ok(ns) = CString::new(RR3_CRED_NAMESPACE) else {
        return Err(-1);
    };
    let Ok(k) = CString::new(key) else {
        return Err(-1);
    };
    let Ok(v) = CString::new(val) else {
        return Err(-1);
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 零初始化；ns/k/v 有效；open 成功才写。
    let opened = unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READWRITE, &mut h) } == ESP_OK;
    let true = opened else { return Err(-3) };
    // SAFETY：h 有效；键值均为有效 C 串；commit 失败回原错误码。
    let r = unsafe { nvs_set_str(h, k.as_ptr(), v.as_ptr()) };
    let r = if r == ESP_OK {
        unsafe { nvs_commit(h) }
    } else {
        r
    };
    unsafe { nvs_close(h) };
    (r == ESP_OK).then_some(()).ok_or_else(|| {
        // 键名级点名（不出值），err 码供真板排障对表 IDF nvs.h。
        rr3_warn("cloud", &format!("NVS 写 {key} 失败 err={r:#x}"));
        r
    })
}

/// 单键删除 + commit（键不存在按幂等成功处理）。
pub(super) fn nvs_del(key: &str) -> Result<(), i32> {
    let Ok(ns) = CString::new(RR3_CRED_NAMESPACE) else {
        return Err(-1);
    };
    let Ok(k) = CString::new(key) else {
        return Err(-1);
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 零初始化；ns/k 有效；open 成功才删。
    let opened = unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READWRITE, &mut h) } == ESP_OK;
    let true = opened else { return Err(-3) };
    // SAFETY：h 有效；键为有效 C 串；erase 后 commit，失败回原码。
    let r = unsafe { nvs_erase_key(h, k.as_ptr()) };
    let r = if r == ESP_OK {
        unsafe { nvs_commit(h) }
    } else {
        r
    };
    unsafe { nvs_close(h) };
    (r == ESP_OK).then_some(()).ok_or_else(|| {
        rr3_warn("cloud", &format!("NVS 删 {key} 失败 err={r:#x}"));
        r
    })
}

/// 键值缓冲上界：key 类用 MAX_KEY，其余用 MAX_BASE。
fn rr3_key_max(key: &str) -> usize {
    if key.ends_with(".key") {
        MAX_KEY
    } else {
        MAX_BASE
    }
}

fn rr3_set_op(ops: &mut Vec<Rr3Op>, key: &'static str, val: &Option<String>) {
    if let Some(v) = val {
        ops.push(Rr3Op::Set(key, v.clone()));
    }
}

fn rr3_del_op(ops: &mut Vec<Rr3Op>, key: &'static str) {
    ops.push(Rr3Op::Del(key));
}

fn rr3_plan_tts(ops: &mut Vec<Rr3Op>, c: &Rr3CloudWrite) {
    rr3_set_op(ops, K_TTS_BASE, &c.base);
    rr3_set_op(ops, K_BASE, &c.base);
    for (k, v) in [
        (K_MODEL, &c.model),
        (K_VOICE, &c.voice),
        (K_ASR_MODEL, &c.asr_model),
        (K_LLM_MODEL, &c.llm_model),
    ] {
        rr3_set_op(ops, k, v);
    }
    rr3_set_op(ops, K_TTS_KEY, &c.key);
    rr3_set_op(ops, K_KEY, &c.key);
    if c.clear_tts_key {
        rr3_del_op(ops, K_TTS_KEY);
        rr3_del_op(ops, K_KEY);
    }
}

fn rr3_plan_llm(ops: &mut Vec<Rr3Op>, c: &Rr3CloudWrite) {
    match c.llm_mode {
        Some(Rr3LlmMode::Override) => rr3_set_op(ops, K_LLM_BASE, &c.llm_base),
        Some(Rr3LlmMode::Inherit) => rr3_del_op(ops, K_LLM_BASE),
        None => {}
    }
    rr3_set_op(ops, K_LLM_KEY, &c.llm_key);
    if c.clear_llm_key {
        rr3_del_op(ops, K_LLM_KEY);
    }
}

/// 写口 → 有序操作表：TTS/LLM 两段；模式/清除显式落定，缺席保留。
pub(super) fn rr3_store_plan(c: &Rr3CloudWrite) -> Vec<Rr3Op> {
    let mut ops = Vec::new();
    rr3_plan_tts(&mut ops, c);
    rr3_plan_llm(&mut ops, c);
    ops
}

fn rr3_snapshot<T: Rr3Kv>(kv: &T, key: &str) -> Option<String> {
    kv.rr3_get(key, rr3_key_max(key))
}

fn rr3_rollback<T: Rr3Kv>(kv: &mut T, done: &[&Rr3Op], snap: &[(&'static str, Option<String>)]) {
    for op in done {
        let key = op.rr3_key();
        let prev = snap
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.clone());
        let r = match prev {
            Some(v) => kv.rr3_set(key, &v),
            None => kv.rr3_del(key),
        };
        if let Err(e) = r {
            rr3_warn("cloud", &format!("NVS 回滚 {key} 失败 err={e:#x}"));
        }
    }
}

fn rr3_snapshot_ops<T: Rr3Kv>(kv: &T, ops: &[Rr3Op]) -> Vec<(&'static str, Option<String>)> {
    let mut snap: Vec<(&'static str, Option<String>)> = Vec::new();
    for op in ops {
        let key = op.rr3_key();
        if !snap.iter().any(|(k, _)| *k == key) {
            snap.push((key, rr3_snapshot(kv, key)));
        }
    }
    snap
}

fn rr3_del_present<T: Rr3Kv>(
    kv: &mut T,
    key: &'static str,
    snap: &[(&'static str, Option<String>)],
) -> Result<(), i32> {
    let absent = snap
        .iter()
        .find(|(x, _)| x == &key)
        .is_some_and(|(_, v)| v.is_none());
    if absent {
        Ok(())
    } else {
        kv.rr3_del(key)
    }
}

fn rr3_apply_one<T: Rr3Kv>(
    kv: &mut T,
    op: &Rr3Op,
    snap: &[(&'static str, Option<String>)],
) -> Result<(), i32> {
    match op {
        Rr3Op::Set(k, v) => kv.rr3_set(k, v),
        Rr3Op::Del(k) => rr3_del_present(kv, k, snap),
    }
}

/// 事务落盘：先快照全部触达键，再顺序落写；中段失败按已写逆序回滚。
pub(super) fn rr3_store_apply<T: Rr3Kv>(kv: &mut T, ops: &[Rr3Op]) -> Result<(), i32> {
    let snap = rr3_snapshot_ops(kv, ops);
    let mut done: Vec<&Rr3Op> = Vec::new();
    for op in ops {
        if let Err(e) = rr3_apply_one(kv, op, &snap) {
            rr3_rollback(kv, &done, &snap);
            return Err(e);
        }
        done.push(op);
    }
    Ok(())
}

pub(super) fn tts_base() -> Option<String> {
    nvs_get(K_TTS_BASE, MAX_BASE).or_else(|| nvs_get(K_BASE, MAX_BASE))
}
pub(super) fn tts_key() -> String {
    nvs_get(K_TTS_KEY, MAX_KEY)
        .or_else(|| nvs_get(K_KEY, MAX_KEY))
        .unwrap_or_default()
}
pub(super) fn llm_base_of(base: &str) -> String {
    nvs_get(K_LLM_BASE, MAX_BASE).unwrap_or_else(|| rr3_api_root(base))
}
pub(super) fn llm_key_of(tkey: &str) -> String {
    nvs_get(K_LLM_KEY, MAX_KEY).unwrap_or_else(|| tkey.to_string())
}
