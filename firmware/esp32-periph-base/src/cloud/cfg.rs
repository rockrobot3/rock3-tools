// SPDX-License-Identifier: Apache-2.0
//! 云配置与凭据（NVS）：TTS/ASR/LLM 的 rock3-base/model/voice/key 读写、形制门与写口解析。
//! key 只存 NVS，永不出日志/回显（零回显墙同 `cred`）。本件不碰 HTTP/线程——
//! 传输在 `cloud/http`，编排在 `cloud`，流式播放在 `cloud/tts`。

use std::ffi::CString;

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_get_str, nvs_handle_t, nvs_open, nvs_open_mode_t_NVS_READONLY,
    nvs_open_mode_t_NVS_READWRITE, nvs_set_str, ESP_OK,
};
use serde_json::Value;

use crate::cred::RR3_CRED_NAMESPACE;

/// 归一化 API 根（含版本段，如 `https://api.openai.com/v1`）：
/// 自动补 https、去尾部 `/`、剥离误填的完整端点、缺版本段时补 `/v1`。
pub(crate) fn rr3_api_root(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        return s;
    }
    if !s.contains("://") {
        s = format!("https://{s}");
    }
    for tail in ["/audio/speech", "/audio/transcriptions", "/chat/completions"] {
        if let Some(head) = s.strip_suffix(tail) {
            s = head.trim_end_matches('/').to_string();
        }
    }
    let last = s.rsplit('/').next().unwrap_or("");
    let mut chars = last.chars();
    let has_ver = matches!(chars.next(), Some('v'))
        && chars.next().is_some_and(|c| c.is_ascii_digit());
    if !has_ver {
        s.push_str("/v1");
    }
    s
}

/// NVS 键（≤15 B）：base URL / key / TTS 模型行 / 音色 / ASR 与 LLM 模型行。
const K_BASE: &str = "cloud.base";
const K_KEY: &str = "cloud.key";
const K_MODEL: &str = "tts.model";
const K_VOICE: &str = "tts.voice";
/// W6-2：对话链两跳的模型行（供应商模型名归配置，不编译进固件）。
const K_ASR_MODEL: &str = "asr.model";
const K_LLM_MODEL: &str = "llm.model";
/// LLM 基址（**完整 API 根，含版本段**；与 cloud.base 主机根不同义——Pi 侧
/// `[rr3-brain.model].base_url` 同口径）。缺席时回退 `{cloud.base}/v1`。
const K_LLM_BASE: &str = "llm.base";
/// 值上限（写口与读口同门；超形即拒，防 NVS 被大值撑爆）。
const MAX_BASE: usize = 128;
const MAX_KEY: usize = 160;
const MAX_MODEL: usize = 64;
const MAX_VOICE: usize = 64;
/// 单条朗读文本上限（与 `/say` body 的 512 B 上界同源）。
const MAX_TEXT: usize = 512;

/// 云 TTS 配置（key 零回显：不派生 `Debug`；跨模块只读字段）。
pub(crate) struct Rr3CloudCfg {
    pub(crate) base: String,
    pub(crate) key: String,
    pub(crate) model: String,
    pub(crate) voice: String,
}

impl Rr3CloudCfg {
    /// 端点 URL（OpenAI 公开格式：`{API 根}/audio/speech`，兼容旧的裸主机根）。
    pub(crate) fn url(&self) -> String {
        format!("{}/audio/speech", rr3_api_root(&self.base))
    }
}

/// 写口 body：rock3-base/model/voice 必填，key/asr_model/llm_model 可选（缺席＝保留旧值）。
struct Rr3CloudWrite {
    base: String,
    model: String,
    voice: String,
    key: Option<String>,
    asr_model: Option<String>,
    llm_model: Option<String>,
    llm_base: Option<String>,
}

/// 对话链配置（W6：ASR/LLM 两跳；key 零回显，不派生 Debug）。
pub(crate) struct Rr3DialogCfg {
    /// API 根（含版本段；ASR 拼 `/audio/transcriptions`）。
    pub(crate) base: String,
    /// 完整 API 根（LLM 拼 `/chat/completions`）。
    pub(crate) llm_base: String,
    pub(crate) key: String,
    pub(crate) asr_model: String,
    pub(crate) llm_model: String,
}

// ---------------------------------------------------------------------------
// NVS 读写（namespace 与 WiFi 凭据同库；键名级点名，永不出值）
// ---------------------------------------------------------------------------

/// 单键读出：缺失/超形/坏 UTF-8 一律 None（fail-honest，不猜）。
fn nvs_get(key: &str, max: usize) -> Option<String> {
    let Ok(ns) = CString::new(RR3_CRED_NAMESPACE) else {
        return None;
    };
    let Ok(k) = CString::new(key) else {
        return None;
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 为本地零初始化句柄槽；ns/k 活到调用结束；open 失败不解引用 h。
    let opened = unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READONLY, &mut h) } == ESP_OK;
    let mut buf = vec![0u8; max + 1];
    let mut len = buf.len();
    // SAFETY：h 由刚成功的 open 写入；缓冲按 max+1 可写；长度指针初值为容量。
    let read = opened
        && unsafe { nvs_get_str(h, k.as_ptr(), buf.as_mut_ptr() as *mut _, &mut len) } == ESP_OK;
    // SAFETY：无论读成败，句柄都由本函数成对关闭。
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
    // SAFETY：h 本地零初始化；ns/k/v 活到调用结束；open 成功才进入写路径。
    let opened = unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READWRITE, &mut h) } == ESP_OK;
    let true = opened else { return Err(-3) };
    // SAFETY：h 已成功打开；键值均为有效 C 串。
    let r = unsafe { nvs_set_str(h, k.as_ptr(), v.as_ptr()) };
    // SAFETY：h 有效；commit 失败回原错误码。
    let r = if r == ESP_OK {
        unsafe { nvs_commit(h) }
    } else {
        r
    };
    // SAFETY：句柄成对关闭。
    unsafe { nvs_close(h) };
    (r == ESP_OK).then_some(()).ok_or_else(|| {
        // 键名级点名（不出值），err 码供真板排障对表 IDF nvs.h。
        eprintln!("[cloud] NVS 写 {key} 失败 err={r:#x}");
        r
    })
}

/// 读云 TTS 配置（每次取数现读——面板写入下一轮生效，不缓存）。
pub(crate) fn rr3_cloud_cfg() -> Result<Rr3CloudCfg, &'static str> {
    let Some(base) = nvs_get(K_BASE, MAX_BASE) else {
        return Err("缺 cloud.base");
    };
    let Some(model) = nvs_get(K_MODEL, MAX_MODEL) else {
        return Err("缺 tts.model");
    };
    let Some(voice) = nvs_get(K_VOICE, MAX_VOICE) else {
        return Err("缺 tts.voice");
    };
    let key = nvs_get(K_KEY, MAX_KEY).unwrap_or_default();
    let ok = base.starts_with("https://") && !model.is_empty() && !voice.is_empty();
    let true = ok else {
        return Err("云配置不完整或 base 非 https");
    };
    Ok(Rr3CloudCfg {
        base,
        key,
        model,
        voice,
    })
}

/// 读对话链配置（ASR/LLM；与 TTS 同库同 base，key 可空＝local 免鉴权）。
pub(crate) fn rr3_dialog_cfg() -> Result<Rr3DialogCfg, &'static str> {
    let Some(base) = nvs_get(K_BASE, MAX_BASE) else {
        return Err("缺 cloud.base");
    };
    let Some(asr_model) = nvs_get(K_ASR_MODEL, MAX_MODEL) else {
        return Err("缺 asr.model");
    };
    let Some(llm_model) = nvs_get(K_LLM_MODEL, MAX_MODEL) else {
        return Err("缺 llm.model");
    };
    // LLM 基址：显式键优先，缺席回退同源 API 根（自动归一化版本段）。
    let llm_base = nvs_get(K_LLM_BASE, MAX_BASE)
        .unwrap_or_else(|| rr3_api_root(&base));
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
        key: nvs_get(K_KEY, MAX_KEY).unwrap_or_default(),
        asr_model,
        llm_model,
    })
}

// ---------------------------------------------------------------------------
// 写口：body 解析 / 形制 / 落 NVS
// ---------------------------------------------------------------------------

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

/// 写口字段面：三必填 + 四可选（缺席保留旧值）。
fn rr3_cloud_opts(v: &Value) -> Result<[Option<String>; 4], &'static str> {
    let mut out: [Option<String>; 4] = Default::default();
    for (i, k) in ["key", "asr_model", "llm_model", "llm_base"]
        .iter()
        .enumerate()
    {
        out[i] = rr3_opt_field(v, k)?.map(str::to_string);
    }
    Ok(out)
}

fn rr3_cloud_fields(v: &Value) -> Result<Rr3CloudWrite, &'static str> {
    let [key, asr_model, llm_model, llm_base] = rr3_cloud_opts(v)?;
    Ok(Rr3CloudWrite {
        base: rr3_field(v, "base")?.to_string(),
        model: rr3_field(v, "model")?.to_string(),
        voice: rr3_field(v, "voice")?.to_string(),
        key,
        asr_model,
        llm_model,
        llm_base,
    })
}

/// 形制门（清单式：https 前缀、非空、长度上限；key 可缺省）。
fn rr3_cloud_check(c: &Rr3CloudWrite) -> Result<(), &'static str> {
    let checks = [
        c.base.starts_with("https://"),
        c.base.len() <= MAX_BASE,
        !c.model.is_empty(),
        c.model.len() <= MAX_MODEL,
        !c.voice.is_empty(),
        c.voice.len() <= MAX_VOICE,
        c.key.as_ref().is_none_or(|k| k.len() <= MAX_KEY),
        rr3_opt_len_ok(&c.asr_model),
        rr3_opt_len_ok(&c.llm_model),
        c.llm_base
            .as_ref()
            .is_none_or(|b| b.starts_with("https://") && b.len() <= MAX_BASE),
    ];
    let true = checks.iter().all(|b| *b) else {
        return Err("云配置形制不合（https/长度门）");
    };
    Ok(())
}

/// 可选模型行形制：缺席合法；在场须非空且 ≤ [`MAX_MODEL`]。
fn rr3_opt_len_ok(v: &Option<String>) -> bool {
    v.as_ref()
        .is_none_or(|s| !s.is_empty() && s.len() <= MAX_MODEL)
}

/// 落 NVS：三必填键 + 可选 key/asr_model/llm_model（缺席保留旧值）。
fn rr3_cloud_store(c: &Rr3CloudWrite) -> Result<(), i32> {
    for (key, val) in [
        (K_BASE, Some(c.base.as_str())),
        (K_MODEL, Some(c.model.as_str())),
        (K_VOICE, Some(c.voice.as_str())),
        (K_KEY, c.key.as_deref()),
        (K_ASR_MODEL, c.asr_model.as_deref()),
        (K_LLM_MODEL, c.llm_model.as_deref()),
        (K_LLM_BASE, c.llm_base.as_deref()),
    ] {
        if let Some(val) = val {
            let Ok(()) = nvs_set(key, val) else {
                return Err(-2);
            };
        }
    }
    Ok(())
}

/// 写口总入口（handler 只做 token/应答）：解析 → 形制 → NVS。
pub(crate) fn rr3_cloud_write(body: &[u8]) -> Result<(), &'static str> {
    let mut req = rr3_cloud_body(body)?;
    req.base = rr3_api_root(&req.base);
    req.llm_base = req.llm_base.as_deref().map(rr3_api_root).filter(|b| !b.is_empty());
    rr3_cloud_check(&req)?;
    let Ok(()) = rr3_cloud_store(&req) else {
        return Err("NVS 写入失败（串口有 err 码）");
    };
    println!(
        "[cloud] 配置已写入 NVS（key={}，asr_model={}，llm_model={}，llm_base={}）",
        req.key.as_ref().map_or("保留", |_| "更新"),
        req.asr_model.as_ref().map_or("保留", |_| "更新"),
        req.llm_model.as_ref().map_or("保留", |_| "更新"),
        req.llm_base.as_ref().map_or("缺省/保留", |_| "更新")
    );
    Ok(())
}

/// 云配置读回（面板预填用）：只暴露非密钥字段与 key_set 布尔，key 零回显。
pub(crate) fn rr3_cloud_summary_json() -> String {
    let base = nvs_get(K_BASE, MAX_BASE).unwrap_or_default();
    let model = nvs_get(K_MODEL, MAX_MODEL).unwrap_or_default();
    let voice = nvs_get(K_VOICE, MAX_VOICE).unwrap_or_default();
    let asr_model = nvs_get(K_ASR_MODEL, MAX_MODEL).unwrap_or_default();
    let llm_model = nvs_get(K_LLM_MODEL, MAX_MODEL).unwrap_or_default();
    let llm_base = nvs_get(K_LLM_BASE, MAX_BASE).unwrap_or_else(|| {
        if base.is_empty() {
            String::new()
        } else {
            rr3_api_root(&base)
        }
    });
    let key_set = nvs_get(K_KEY, MAX_KEY).is_some_and(|k| !k.is_empty());
    serde_json::json!({
        "ok": true,
        "base": base,
        "model": model,
        "voice": voice,
        "asr_model": asr_model,
        "llm_model": llm_model,
        "llm_base": llm_base,
        "key_set": key_set,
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
