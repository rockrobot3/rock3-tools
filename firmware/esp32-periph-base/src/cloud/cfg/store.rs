// SPDX-License-Identifier: Apache-2.0
//! 云配置 NVS 存取适配：单键读写删与读回视图；键名级点名，值永不出日志/错误。
//! 纯事务计划/回滚在 [`super::plan`]，本件只做平台存储绑定。

use std::ffi::CString;

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_erase_key, nvs_get_str, nvs_handle_t, nvs_open,
    nvs_open_mode_t_NVS_READONLY, nvs_open_mode_t_NVS_READWRITE, nvs_set_str,
    ESP_ERR_NVS_NOT_FOUND, ESP_OK,
};

use super::fields::{
    K_BASE, K_KEY, K_LLM_BASE, K_LLM_KEY, K_TTS_BASE, K_TTS_KEY, MAX_BASE, MAX_KEY,
};
use super::plan::Rr3Kv;
use super::rr3_api_root;
use crate::cred::RR3_CRED_NAMESPACE;
use crate::log::rr3_warn;

pub(crate) struct Rr3NvsKv;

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
    let r = if r == ESP_ERR_NVS_NOT_FOUND {
        ESP_OK
    } else {
        r
    };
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
