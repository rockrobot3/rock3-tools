// SPDX-License-Identifier: Apache-2.0
//! 云配置与凭据（NVS）：TTS/ASR 与 LLM 独立 base/key/model 读写与形制门；
//! key 只存 NVS 零回显；写读共用一把锁串行化，本件不碰 HTTP/线程。

use std::sync::Mutex;

use crate::log::rr3_info;
use serde_json::Value;

mod fields;
mod store;
use fields::{rr3_cloud_body, rr3_cloud_check, Rr3CloudWrite, Rr3LlmMode};
use store::{
    llm_base_of, llm_key_of, nvs_get, rr3_store_apply, rr3_store_plan, tts_base, tts_key, Rr3NvsKv,
};

/// 归一化 API 根：补 https、去尾 `/`、剥离端点后缀、缺版本段补 `/v1`。
pub(crate) fn rr3_api_root(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        return s;
    }
    if !s.contains("://") {
        s = format!("https://{s}");
    }
    let tails = [
        "/audio/speech",
        "/audio/transcriptions",
        "/chat/completions",
    ];
    let cut = tails.iter().find_map(|t| s.strip_suffix(t)).unwrap_or(&s);
    s = cut.trim_end_matches('/').to_string();
    let last = s.rsplit('/').next().unwrap_or("");
    let has_ver = last
        .strip_prefix('v')
        .and_then(|t| t.as_bytes().first())
        .is_some_and(|b| b.is_ascii_digit());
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

/// 云配置读写串行锁：写事务与读回不得互见半配置。
static RR3_CLOUD_LOCK: Mutex<()> = Mutex::new(());

fn rr3_cloud_locked<T>(f: impl FnOnce() -> T) -> T {
    let _guard = RR3_CLOUD_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    f()
}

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
/// 对话链配置（ASR 用 TTS/ASR 凭据；LLM 独立 base/key；不派生 Debug）。
pub(crate) struct Rr3DialogCfg {
    pub(crate) base: String,
    pub(crate) llm_base: String,
    pub(crate) key: String,
    pub(crate) llm_key: String,
    pub(crate) asr_model: String,
    pub(crate) llm_model: String,
}

pub(crate) fn rr3_cloud_cfg() -> Result<Rr3CloudCfg, &'static str> {
    rr3_cloud_locked(|| {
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
    })
}

/// 对话链配置（ASR 用 TTS/ASR 凭据，LLM 用独立 base/key；inherit 时跟随 TTS 根）。
pub(crate) fn rr3_dialog_cfg() -> Result<Rr3DialogCfg, &'static str> {
    rr3_cloud_locked(|| {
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
    })
}

// 写口：body 解析 / 归一化 / 形制 / 事务落 NVS。

/// 写口 body 归一化：base 补默认协议与版本段；llm_base 同门。
fn rr3_cloud_norm(mut req: Rr3CloudWrite) -> Rr3CloudWrite {
    req.base = req.base.as_deref().map(rr3_api_root);
    req.llm_base = req
        .llm_base
        .as_deref()
        .map(rr3_api_root)
        .filter(|b| !b.is_empty());
    req
}

/// 写口日志/点名（只报动作，值永不出日志）。
fn rr3_cloud_log(c: &Rr3CloudWrite) {
    let mode = match c.llm_mode {
        Some(Rr3LlmMode::Inherit) => "inherit",
        Some(Rr3LlmMode::Override) => "override",
        None => "保留",
    };
    rr3_info(
        "cloud",
        &format!(
            "配置已写入 NVS（tts_base={}，tts_key={}，llm_model={}，llm_base={}，llm_key={}）",
            c.base.as_ref().map_or("保留", |_| "更新"),
            if c.clear_tts_key {
                "清除"
            } else {
                c.key.as_ref().map_or("保留", |_| "更新")
            },
            c.llm_model.as_ref().map_or("保留", |_| "更新"),
            mode,
            if c.clear_llm_key {
                "清除"
            } else {
                c.llm_key.as_ref().map_or("保留", |_| "更新")
            }
        ),
    );
}

/// 写口总入口（handler 只做 token/应答）：解析 → 归一化 → 形制 → 事务落盘。
pub(crate) fn rr3_cloud_write(body: &[u8]) -> Result<(), &'static str> {
    rr3_cloud_locked(|| {
        let req = rr3_cloud_norm(rr3_cloud_body(body)?);
        rr3_cloud_check(&req)?;
        let ops = rr3_store_plan(&req);
        let Ok(()) = rr3_store_apply(&mut Rr3NvsKv, &ops) else {
            return Err("NVS 写入失败（串口有 err 码）");
        };
        rr3_cloud_log(&req);
        Ok(())
    })
}

/// LLM base 生效视图：自有覆盖优先，否则跟随 TTS 根（inherit 缺省回退）。
fn rr3_llm_view(base: &str, own: &str) -> (String, &'static str) {
    if !own.is_empty() {
        return (own.to_string(), "override");
    }
    if base.is_empty() {
        return (String::new(), "inherit");
    }
    (rr3_api_root(base), "inherit")
}

/// 云配置读回（面板预填用）：原始值 + 生效值 + 来源；key 只给布尔零回显。
pub(crate) fn rr3_cloud_json() -> String {
    rr3_cloud_locked(|| {
        let base = tts_base().unwrap_or_default();
        let model = nvs_get(K_MODEL, MAX_MODEL).unwrap_or_default();
        let voice = nvs_get(K_VOICE, MAX_VOICE).unwrap_or_default();
        let asr_model = nvs_get(K_ASR_MODEL, MAX_MODEL).unwrap_or_default();
        let llm_model = nvs_get(K_LLM_MODEL, MAX_MODEL).unwrap_or_default();
        let llm_own = nvs_get(K_LLM_BASE, MAX_BASE).unwrap_or_default();
        let (llm_eff, llm_src) = rr3_llm_view(&base, &llm_own);
        let key = tts_key();
        let key_set = !key.is_empty();
        let llm_key_own = nvs_get(K_LLM_KEY, MAX_KEY).is_some_and(|v| !v.is_empty());
        let llm_key_eff = !llm_key_of(&key).is_empty();
        serde_json::json!({
            "ok": true,
            "base": base,
            "model": model,
            "voice": voice,
            "asr_model": asr_model,
            "llm_model": llm_model,
            "llm_base": llm_own,
            "llm_base_effective": llm_eff,
            "llm_base_source": llm_src,
            "key_set": key_set,
            "tts_key_set": key_set,
            "llm_key_own": llm_key_own,
            "llm_key_effective": llm_key_eff,
            "llm_key_set": llm_key_eff,
        })
        .to_string()
    })
}

/// `/api/board/say` 的 body 解析（text 非空且 ≤512 B）。
pub(crate) fn rr3_say_body(body: &[u8]) -> Result<String, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let text = v
        .get("text")
        .and_then(Value::as_str)
        .ok_or("字段缺席或非串")?;
    let ok = !text.is_empty() && text.len() <= MAX_TEXT;
    let true = ok else {
        return Err("text 空或超 512B");
    };
    Ok(text.to_string())
}

#[cfg(test)]
mod tests;
