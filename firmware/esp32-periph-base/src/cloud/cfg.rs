// SPDX-License-Identifier: Apache-2.0
//! 云配置与凭据（NVS）：TTS/ASR 与 LLM 独立 base/key/model 读写与形制门；
//! key 只存 NVS 零回显；本件不碰 HTTP/线程。

use std::ffi::CString;

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_get_str, nvs_handle_t, nvs_open, nvs_open_mode_t_NVS_READONLY,
    nvs_open_mode_t_NVS_READWRITE, nvs_set_str, ESP_OK,
};
use serde_json::Value;

use crate::cred::RR3_CRED_NAMESPACE;

/// 归一化 API 根：补 https、去尾 `/`、剥离端点后缀、缺版本段补 `/v1`。
pub(crate) fn rr3_api_root(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        return s;
    }
    if !s.contains("://") {
        s = format!("https://{s}");
    }
    for tail in [
        "/audio/speech",
        "/audio/transcriptions",
        "/chat/completions",
    ] {
        if let Some(head) = s.strip_suffix(tail) {
            s = head.trim_end_matches('/').to_string();
        }
    }
    let last = s.rsplit('/').next().unwrap_or("");
    let mut chars = last.chars();
    let has_ver =
        matches!(chars.next(), Some('v')) && chars.next().is_some_and(|c| c.is_ascii_digit());
    if !has_ver {
        s.push_str("/v1");
    }
    s
}
/// NVS 键（≤15 B）：TTS/ASR 与 LLM 分离配置；旧 `cloud.base/key` 读时回退。
const K_BASE: &str = "cloud.base";
const K_KEY: &str = "cloud.key";
const K_TTS_BASE: &str = "tts.base";
const K_TTS_KEY: &str = "tts.key";
const K_MODEL: &str = "tts.model";
const K_VOICE: &str = "tts.voice";
/// W6-2：对话链两跳的模型行（供应商模型名归配置，不编译进固件）。
const K_ASR_MODEL: &str = "asr.model";
const K_LLM_MODEL: &str = "llm.model";
const K_LLM_KEY: &str = "llm.key";
/// LLM 基址（**完整 API 根，含版本段**；与 tts.base 主机根不同义）。
const K_LLM_BASE: &str = "llm.base";
// 值上限（写口与读口同门；超形即拒）。
const MAX_BASE: usize = 128;
const MAX_KEY: usize = 160;
const MAX_MODEL: usize = 64;
const MAX_VOICE: usize = 64;
const MAX_TEXT: usize = 512;

/// 云 TTS 配置（key 零回显，不派生 Debug）。
pub(crate) struct Rr3CloudCfg {
    pub(crate) base: String,
    pub(crate) key: String,
    pub(crate) model: String,
    pub(crate) voice: String,
}
impl Rr3CloudCfg {
    pub(crate) fn url(&self) -> String {
        format!("{}/audio/speech", rr3_api_root(&self.base))
    }
}
/// 写口 body：TTS 段与 LLM 段可独立提交，缺席保留旧值。
struct Rr3CloudWrite {
    base: Option<String>,
    model: Option<String>,
    voice: Option<String>,
    key: Option<String>,
    asr_model: Option<String>,
    llm_model: Option<String>,
    llm_base: Option<String>,
    llm_key: Option<String>,
}
/// 对话链配置（ASR 用 TTS/ASR 凭据；LLM 独立 base/key；不派生 Debug）。
pub(crate) struct Rr3DialogCfg {
    pub(crate) base: String,
    pub(crate) llm_base: String,
    pub(crate) key: String,
    pub(crate) llm_key: String,
    pub(crate) asr_model: String,
    pub(crate) llm_model: String,
}
// NVS 读写（与 WiFi 凭据同库；键名级点名，永不出值）。

/// 单键读出：缺失/超形/坏 UTF-8 一律 None。
fn nvs_get(key: &str, max: usize) -> Option<String> {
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
fn nvs_set(key: &str, val: &str) -> Result<(), i32> {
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
fn tts_base() -> Option<String> {
    nvs_get(K_TTS_BASE, MAX_BASE).or_else(|| nvs_get(K_BASE, MAX_BASE))
}
fn tts_key() -> String {
    nvs_get(K_TTS_KEY, MAX_KEY)
        .or_else(|| nvs_get(K_KEY, MAX_KEY))
        .unwrap_or_default()
}
fn llm_base_of(base: &str) -> String {
    nvs_get(K_LLM_BASE, MAX_BASE).unwrap_or_else(|| rr3_api_root(base))
}
fn llm_key_of(tkey: &str) -> String {
    nvs_get(K_LLM_KEY, MAX_KEY).unwrap_or_else(|| tkey.to_string())
}
pub(crate) fn rr3_cloud_cfg() -> Result<Rr3CloudCfg, &'static str> {
    let Some(base) = tts_base() else {
        return Err("缺 tts.base");
    };
    let Some(model) = nvs_get(K_MODEL, MAX_MODEL) else {
        return Err("缺 tts.model");
    };
    let Some(voice) = nvs_get(K_VOICE, MAX_VOICE) else {
        return Err("缺 tts.voice");
    };
    let ok = base.starts_with("https://") && !model.is_empty() && !voice.is_empty();
    let true = ok else {
        return Err("云配置不完整或 base 非 https");
    };
    Ok(Rr3CloudCfg {
        base,
        key: tts_key(),
        model,
        voice,
    })
}

/// 对话链配置（ASR 用 TTS/ASR 凭据，LLM 用独立 base/key）。
pub(crate) fn rr3_dialog_cfg() -> Result<Rr3DialogCfg, &'static str> {
    let Some(base) = tts_base() else {
        return Err("缺 tts.base");
    };
    let Some(asr_model) = nvs_get(K_ASR_MODEL, MAX_MODEL) else {
        return Err("缺 asr.model");
    };
    let Some(llm_model) = nvs_get(K_LLM_MODEL, MAX_MODEL) else {
        return Err("缺 llm.model");
    };
    let llm_base = llm_base_of(&base);
    let key = tts_key();
    let llm_key = llm_key_of(&key);
    let ok = base.starts_with("https://")
        && llm_base.starts_with("https://")
        && !asr_model.is_empty()
        && !llm_model.is_empty();
    let true = ok else {
        return Err("对话配置不完整或 base 非 https");
    };
    Ok(Rr3DialogCfg {
        base,
        llm_base,
        key,
        llm_key,
        asr_model,
        llm_model,
    })
}

// 写口：body 解析 / 形制 / 落 NVS。

/// JSON 取串字段（缺失/非串统一错误）。
fn rr3_field<'a>(v: &'a Value, k: &str) -> Result<&'a str, &'static str> {
    v.get(k).and_then(Value::as_str).ok_or("字段缺席或非串")
}

/// JSON 可选串字段：缺席＝None，非串＝Err。
fn rr3_opt_field<'a>(v: &'a Value, k: &str) -> Result<Option<&'a str>, &'static str> {
    match v.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err("字段非串"),
    }
}

/// 写口 body 解析：字节面 JSON 门（纯函数，单测钉域）。
fn rr3_cloud_body(body: &[u8]) -> Result<Rr3CloudWrite, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    rr3_cloud_fields(&v)
}

/// 写口字段面：TTS 段与 LLM 段可独立提交，至少提交一段。
fn rr3_cloud_opts(v: &Value) -> Result<[Option<String>; 8], &'static str> {
    let mut out: [Option<String>; 8] = Default::default();
    for (i, k) in [
        "base",
        "model",
        "voice",
        "key",
        "asr_model",
        "llm_model",
        "llm_base",
        "llm_key",
    ]
    .iter()
    .enumerate()
    {
        out[i] = rr3_opt_field(v, k)?.map(str::to_string);
    }
    Ok(out)
}

fn rr3_cloud_fields(v: &Value) -> Result<Rr3CloudWrite, &'static str> {
    let [base, model, voice, key, asr_model, llm_model, llm_base, llm_key] = rr3_cloud_opts(v)?;
    let tts_any = [
        base.is_some(),
        model.is_some(),
        voice.is_some(),
        key.is_some(),
        asr_model.is_some(),
    ]
    .iter()
    .any(|x| *x);
    let llm_any = [llm_model.is_some(), llm_base.is_some(), llm_key.is_some()]
        .iter()
        .any(|x| *x);
    let tts_missing = [base.is_none(), model.is_none(), voice.is_none()]
        .iter()
        .any(|x| *x);
    let tts_need = [tts_any, tts_missing].iter().all(|x| *x);
    let llm_bad = [llm_any, llm_model.as_deref().is_none_or(str::is_empty)]
        .iter()
        .all(|x| *x);
    let any = [tts_any, llm_any].iter().any(|x| *x);
    if !any {
        return Err("缺少云配置字段（base/llm_model）");
    }
    if tts_need {
        return Err("TTS 配置须含 base/model/voice");
    }
    if llm_bad {
        return Err("LLM 配置须含 llm_model");
    }
    Ok(Rr3CloudWrite {
        base,
        model,
        voice,
        key,
        asr_model,
        llm_model,
        llm_base,
        llm_key,
    })
}

/// 形制门（清单式：https 前缀、非空、长度上限；key 可缺省）。
fn rr3_cloud_check(c: &Rr3CloudWrite) -> Result<(), &'static str> {
    let url_ok = |b: &Option<String>| {
        b.as_ref().is_none_or(|s| {
            [s.starts_with("https://"), s.len() <= MAX_BASE]
                .iter()
                .all(|x| *x)
        })
    };
    let str_ok = |s: &Option<String>, max: usize| {
        s.as_ref()
            .is_none_or(|v| [!v.is_empty(), v.len() <= max].iter().all(|x| *x))
    };
    let key_ok = |k: &Option<String>| k.as_ref().is_none_or(|v| v.len() <= MAX_KEY);
    let checks = [
        url_ok(&c.base),
        str_ok(&c.model, MAX_MODEL),
        str_ok(&c.voice, MAX_VOICE),
        [key_ok(&c.key), key_ok(&c.llm_key)].iter().all(|x| *x),
        rr3_opt_len_ok(&c.asr_model),
        rr3_opt_len_ok(&c.llm_model),
        url_ok(&c.llm_base),
    ];
    if !checks.iter().all(|b| *b) {
        return Err("云配置形制不合（https/长度门）");
    }
    Ok(())
}

/// 可选模型行形制：缺席合法；在场须非空且 ≤ [`MAX_MODEL`]。
fn rr3_opt_len_ok(v: &Option<String>) -> bool {
    v.as_ref()
        .is_none_or(|s| !s.is_empty() && s.len() <= MAX_MODEL)
}

/// 落 NVS：TTS 独立键并同步旧 cloud.base/key；LLM 独立键；缺席保留旧值。
fn rr3_cloud_store(c: &Rr3CloudWrite) -> Result<(), i32> {
    let tts_pairs = [
        (K_TTS_BASE, c.base.as_deref()),
        (K_BASE, c.base.as_deref()),
        (K_MODEL, c.model.as_deref()),
        (K_VOICE, c.voice.as_deref()),
        (K_TTS_KEY, c.key.as_deref()),
        (K_KEY, c.key.as_deref()),
        (K_ASR_MODEL, c.asr_model.as_deref()),
    ];
    let llm_pairs = [
        (K_LLM_MODEL, c.llm_model.as_deref()),
        (K_LLM_BASE, c.llm_base.as_deref()),
        (K_LLM_KEY, c.llm_key.as_deref()),
    ];
    for (key, val) in tts_pairs.into_iter().chain(llm_pairs) {
        if let Some(val) = val {
            let Ok(()) = nvs_set(key, val) else {
                return Err(-2);
            };
        }
    }
    Ok(())
}

/// 写口总入口（handler 只做 token/应答）：解析 → 归一化 → 形制 → NVS。
pub(crate) fn rr3_cloud_write(body: &[u8]) -> Result<(), &'static str> {
    let mut req = rr3_cloud_body(body)?;
    req.base = req.base.as_deref().map(rr3_api_root);
    req.llm_base = req
        .llm_base
        .as_deref()
        .map(rr3_api_root)
        .filter(|b| !b.is_empty());
    rr3_cloud_check(&req)?;
    let Ok(()) = rr3_cloud_store(&req) else {
        return Err("NVS 写入失败（串口有 err 码）");
    };
    println!(
        "[cloud] 配置已写入 NVS（tts_base={}，tts_key={}，llm_model={}，llm_base={}，llm_key={}）",
        req.base.as_ref().map_or("保留", |_| "更新"),
        req.key.as_ref().map_or("保留", |_| "更新"),
        req.llm_model.as_ref().map_or("保留", |_| "更新"),
        req.llm_base.as_ref().map_or("缺省/保留", |_| "更新"),
        req.llm_key.as_ref().map_or("保留", |_| "更新")
    );
    Ok(())
}

/// 云配置读回（面板预填用）：只暴露非密钥字段与 key_set 布尔，key 零回显。
pub(crate) fn rr3_cloud_json() -> String {
    let base = tts_base().unwrap_or_default();
    let model = nvs_get(K_MODEL, MAX_MODEL).unwrap_or_default();
    let voice = nvs_get(K_VOICE, MAX_VOICE).unwrap_or_default();
    let asr_model = nvs_get(K_ASR_MODEL, MAX_MODEL).unwrap_or_default();
    let llm_model = nvs_get(K_LLM_MODEL, MAX_MODEL).unwrap_or_default();
    let llm_base = if base.is_empty() && nvs_get(K_LLM_BASE, MAX_BASE).is_none() {
        String::new()
    } else if base.is_empty() {
        nvs_get(K_LLM_BASE, MAX_BASE).unwrap_or_default()
    } else {
        llm_base_of(&base)
    };
    let key = tts_key();
    let key_set = !key.is_empty();
    let llm_key_set = !llm_key_of(&key).is_empty();
    serde_json::json!({
        "ok": true,
        "base": base,
        "model": model,
        "voice": voice,
        "asr_model": asr_model,
        "llm_model": llm_model,
        "llm_base": llm_base,
        "key_set": key_set,
        "llm_key_set": llm_key_set,
    })
    .to_string()
}

/// `/api/board/say` 的 body 解析（text 非空且 ≤512 B）。
pub(crate) fn rr3_say_body(body: &[u8]) -> Result<String, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let text = rr3_field(&v, "text")?;
    let ok = !text.is_empty() && text.len() <= MAX_TEXT;
    let true = ok else {
        return Err("text 空或超 512B");
    };
    Ok(text.to_string())
}

#[cfg(test)]
mod tests;
