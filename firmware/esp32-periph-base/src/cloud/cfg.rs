// SPDX-License-Identifier: Apache-2.0
//! 云配置与凭据（NVS）：TTS/ASR 与 LLM 独立 base/key/model 读写与形制门；
//! key 只存 NVS 零回显；写读共用一把锁串行化，本件不碰 HTTP/线程。

use std::sync::Mutex;

use crate::log::rr3_info;
use serde_json::Value;

mod fields;
mod plan;
mod store;
pub(crate) use fields::rr3_api_root;
use fields::{
    rr3_cloud_body, rr3_cloud_check, rr3_llm_view, Rr3CloudWrite, Rr3LlmMode, K_ASR_MODEL,
    K_LLM_BASE, K_LLM_KEY, K_LLM_MODEL, K_MODEL, K_VOICE, MAX_BASE, MAX_KEY, MAX_MODEL, MAX_VOICE,
};
use plan::{rr3_store_apply, rr3_store_plan};
use store::{llm_base_of, llm_key_of, nvs_get, tts_base, tts_key, Rr3NvsKv};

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
#[cfg(test)]
#[path = "cfg/pure/tests.rs"]
mod tests_pure;
