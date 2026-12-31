// SPDX-License-Identifier: Apache-2.0
//! 云配置 NVS 读写：单键存取与回退链（键名级点名，永不出值）。

use std::ffi::CString;

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_get_str, nvs_handle_t, nvs_open, nvs_open_mode_t_NVS_READONLY,
    nvs_open_mode_t_NVS_READWRITE, nvs_set_str, ESP_OK,
};

use crate::cred::RR3_CRED_NAMESPACE;
use super::{
    rr3_api_root, K_BASE, K_KEY, K_LLM_BASE, K_LLM_KEY, K_TTS_BASE, K_TTS_KEY, MAX_BASE, MAX_KEY,
};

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
        eprintln!("[cloud] NVS 写 {key} 失败 err={r:#x}");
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
