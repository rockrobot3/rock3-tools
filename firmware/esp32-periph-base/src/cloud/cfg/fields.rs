// SPDX-License-Identifier: Apache-2.0
//! 云配置写口字段面（自 `cfg.rs` 拆出）：JSON 解析、LLM base 继承/覆盖与
//! 清除语义、形制门；全为纯函数，单测直接钉域。

use serde_json::Value;

/// LLM base 模式：缺省＝保留现态；inherit＝清自有 base 跟随 TTS；override＝写自有 base。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rr3LlmMode {
    Inherit,
    Override,
}

/// 写口 body：TTS 段与 LLM 段可独立提交，缺席保留旧值；支持显式清除与模式切换。
pub(super) struct Rr3CloudWrite {
    pub(super) base: Option<String>,
    pub(super) model: Option<String>,
    pub(super) voice: Option<String>,
    pub(super) key: Option<String>,
    pub(super) asr_model: Option<String>,
    pub(super) llm_model: Option<String>,
    pub(super) llm_base: Option<String>,
    pub(super) llm_key: Option<String>,
    pub(super) llm_mode: Option<Rr3LlmMode>,
    pub(super) clear_tts_key: bool,
    pub(super) clear_llm_key: bool,
    pub(super) provided: bool,
}

impl Rr3CloudWrite {
    fn rr3_tts_payload(&self) -> bool {
        [
            self.base.is_some(),
            self.model.is_some(),
            self.voice.is_some(),
            self.key.is_some(),
            self.asr_model.is_some(),
        ]
        .iter()
        .any(|x| *x)
    }

    fn rr3_llm_payload(&self) -> bool {
        [
            self.llm_model.is_some(),
            self.llm_base.is_some(),
            self.llm_key.is_some(),
        ]
        .iter()
        .any(|x| *x)
    }

    pub(super) fn rr3_any(&self) -> bool {
        [
            self.rr3_tts_payload(),
            self.rr3_llm_payload(),
            self.llm_mode.is_some(),
            self.clear_tts_key,
            self.clear_llm_key,
        ]
        .iter()
        .any(|x| *x)
    }
}

/// JSON 可选串字段：缺席＝None，非串＝Err。
fn rr3_opt_field<'a>(v: &'a Value, k: &str) -> Result<Option<&'a str>, &'static str> {
    match v.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err("字段非串"),
    }
}

/// JSON 可选布尔字段：缺席＝false，非布尔＝Err。
fn rr3_opt_bool(v: &Value, k: &str) -> Result<bool, &'static str> {
    match v.get(k) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err("字段非布尔"),
    }
}

/// 模式词解析：只认 inherit/override。
fn rr3_mode_word(s: &str) -> Result<Option<Rr3LlmMode>, &'static str> {
    let ok = ["inherit", "override"].contains(&s);
    if !ok {
        return Err("llm_base_mode 只认 inherit|override");
    }
    let m = if s == "inherit" {
        Rr3LlmMode::Inherit
    } else {
        Rr3LlmMode::Override
    };
    Ok(Some(m))
}

fn rr3_mode_parse(v: &Value) -> Result<Option<Rr3LlmMode>, &'static str> {
    let Some(item) = v.get("llm_base_mode") else {
        return Ok(None);
    };
    let Some(s) = item.as_str() else {
        return Err("llm_base_mode 非串");
    };
    rr3_mode_word(s)
}

fn rr3_both(a: bool, b: bool) -> bool {
    a && b
}

/// `llm_base_mode` / `clear_llm_base`：合并为单规范模式；互斥冲突点名拒收。
fn rr3_llm_mode(v: &Value) -> Result<Option<Rr3LlmMode>, &'static str> {
    let mode = rr3_mode_parse(v)?;
    let clear = rr3_opt_bool(v, "clear_llm_base")?;
    let clash = rr3_both(clear, mode == Some(Rr3LlmMode::Override));
    if clash {
        return Err("clear_llm_base 与 llm_base_mode=override 互斥");
    }
    Ok(if clear {
        Some(Rr3LlmMode::Inherit)
    } else {
        mode
    })
}

/// 写口字段提取（顺序固定，缺失/空白 key 归一为保留）。
fn rr3_cloud_opts(v: &Value) -> Result<Rr3CloudWrite, &'static str> {
    let mut cols = [(); 8].map(|_| None::<String>);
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
        cols[i] = rr3_opt_field(v, k)?.map(str::to_string);
    }
    let provided = cols.iter().any(Option::is_some);
    let [base, model, voice, key, asr_model, llm_model, llm_base, llm_key] = cols;
    Ok(Rr3CloudWrite {
        base,
        model,
        voice,
        key: key.filter(|s| !s.is_empty()),
        asr_model,
        llm_model,
        llm_base,
        llm_key: llm_key.filter(|s| !s.is_empty()),
        llm_mode: rr3_llm_mode(v)?,
        clear_tts_key: rr3_opt_bool(v, "clear_tts_key")?,
        clear_llm_key: rr3_opt_bool(v, "clear_llm_key")?,
        provided,
    })
}

/// 段完整性判据（逐条点名，返回首个拒因）。
fn rr3_field_gaps(c: &Rr3CloudWrite) -> Result<(), &'static str> {
    let base_missing = [c.base.is_none(), c.model.is_none(), c.voice.is_none()]
        .iter()
        .any(|x| *x);
    let llm_model_bad = c.llm_model.as_deref().is_none_or(str::is_empty);
    let checks = [
        (
            !(c.rr3_any() || c.provided),
            "缺少云配置字段（base/llm_model）",
        ),
        (
            rr3_both(c.rr3_tts_payload(), base_missing),
            "TTS 配置须含 base/model/voice",
        ),
        (
            rr3_both(c.rr3_llm_payload(), llm_model_bad),
            "LLM 配置须含 llm_model",
        ),
    ];
    for (bad, msg) in checks {
        if bad {
            return Err(msg);
        }
    }
    Ok(())
}

/// 互斥判据：清除与写入/模式与 base 冲突一律点名拒收。
fn rr3_field_conflicts(c: &Rr3CloudWrite) -> Result<(), &'static str> {
    let checks = [
        (
            rr3_both(c.clear_tts_key, c.key.is_some()),
            "key 与 clear_tts_key 互斥",
        ),
        (
            rr3_both(c.clear_llm_key, c.llm_key.is_some()),
            "llm_key 与 clear_llm_key 互斥",
        ),
        (
            rr3_both(
                c.llm_mode == Some(Rr3LlmMode::Inherit),
                c.llm_base.is_some(),
            ),
            "inherit 与 llm_base 互斥",
        ),
        (
            rr3_both(c.llm_mode.is_none(), c.llm_base.is_some()),
            "llm_base 须配合 llm_base_mode=override",
        ),
        (
            rr3_both(
                c.llm_mode == Some(Rr3LlmMode::Override),
                c.llm_base.is_none(),
            ),
            "llm_base_mode=override 须含 llm_base",
        ),
    ];
    for (bad, msg) in checks {
        if bad {
            return Err(msg);
        }
    }
    Ok(())
}

fn rr3_fields_rules(c: &Rr3CloudWrite) -> Result<(), &'static str> {
    rr3_field_conflicts(c)?;
    rr3_field_gaps(c)
}

/// 写口 body 解析：字节面 JSON 门（纯函数，单测钉域）。
pub(super) fn rr3_cloud_body(body: &[u8]) -> Result<Rr3CloudWrite, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let c = rr3_cloud_opts(&v)?;
    rr3_fields_rules(&c)?;
    Ok(c)
}

/// 形制门（清单式：https 前缀、非空、长度上限；key 可缺省）。
pub(super) fn rr3_cloud_check(c: &Rr3CloudWrite) -> Result<(), &'static str> {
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
    let override_ok = c.llm_mode != Some(Rr3LlmMode::Override)
        || c.llm_base
            .as_deref()
            .is_some_and(|s| s.starts_with("https://"));
    let checks = [
        override_ok,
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

/// NVS 键（≤15 B）：TTS/ASR 与 LLM 分离配置；旧 `cloud.base/key` 读时回退。
pub(super) const K_BASE: &str = "cloud.base";
pub(super) const K_KEY: &str = "cloud.key";
pub(super) const K_TTS_BASE: &str = "tts.base";
pub(super) const K_TTS_KEY: &str = "tts.key";
pub(super) const K_MODEL: &str = "tts.model";
pub(super) const K_VOICE: &str = "tts.voice";
/// W6-2：对话链两跳的模型行（供应商模型名归配置，不编译进固件）。
pub(super) const K_ASR_MODEL: &str = "asr.model";
pub(super) const K_LLM_MODEL: &str = "llm.model";
pub(super) const K_LLM_KEY: &str = "llm.key";
/// LLM 基址（**完整 API 根，含版本段**；与 tts.base 主机根不同义）。
pub(super) const K_LLM_BASE: &str = "llm.base";
// 值上限（写口与读口同门；超形即拒）。
pub(super) const MAX_BASE: usize = 128;
pub(super) const MAX_KEY: usize = 160;
pub(super) const MAX_MODEL: usize = 64;
pub(super) const MAX_VOICE: usize = 64;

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

/// LLM base 生效视图：自有覆盖优先，否则跟随 TTS 根（inherit 缺省回退）。
pub(super) fn rr3_llm_view(base: &str, own: &str) -> (String, &'static str) {
    if !own.is_empty() {
        return (own.to_string(), "override");
    }
    if base.is_empty() {
        return (String::new(), "inherit");
    }
    (rr3_api_root(base), "inherit")
}
