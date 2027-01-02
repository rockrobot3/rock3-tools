// SPDX-License-Identifier: Apache-2.0
//! 网关启动配置：监听地址、可选配对令牌、云端端点与密钥、唤醒策略。
//! 全部来自环境变量（密钥不入日志、不落盘）；缺密钥启动期点名拒收。

use rr_intent_mech::wake::{Rr3WakeCfg, RR3_WAKE_ACK_DEFAULT, RR3_WAKE_FOLLOWUP_DEFAULT_MS};

const RR3_LISTEN_DEF: &str = "0.0.0.0:8765";
const RR3_ASR_BASE_DEF: &str = "https://api.siliconflow.cn";
const RR3_LLM_BASE_DEF: &str = "https://api.deepseek.com/v1";
const RR3_TTS_BASE_DEF: &str = "https://api.siliconflow.cn";
const RR3_ASR_MODEL_DEF: &str = "iic/SenseVoiceSmall";
const RR3_LLM_MODEL_DEF: &str = "deepseek-chat";
const RR3_TTS_MODEL_DEF: &str = "FunAudioLLM/CosyVoice2-0.5B";

#[derive(Clone)]
pub struct Rr3Ep {
    pub base: String,
    pub model: String,
    pub key: String,
}

#[derive(Clone)]
pub struct Rr3GwCfg {
    pub listen: String,
    pub token: Option<String>,
    pub asr: Rr3Ep,
    pub llm: Rr3Ep,
    pub tts: Rr3Ep,
    pub wake: Rr3WakeCfg,
}

impl std::fmt::Debug for Rr3Ep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rr3Ep")
            .field("base", &self.base)
            .field("model", &self.model)
            .field("key", &"<redacted>")
            .finish()
    }
}

impl std::fmt::Debug for Rr3GwCfg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rr3GwCfg")
            .field("listen", &self.listen)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("asr", &self.asr)
            .field("llm", &self.llm)
            .field("tts", &self.tts)
            .field("wake", &self.wake)
            .finish()
    }
}

fn rr3_val(get: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    get(name)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn rr3_env_or(get: &impl Fn(&str) -> Option<String>, name: &str, def: &str) -> String {
    rr3_val(get, name).unwrap_or_else(|| def.to_string())
}

fn rr3_base(
    get: &impl Fn(&str) -> Option<String>,
    name: &str,
    def: &str,
) -> Result<String, String> {
    let base = rr3_env_or(get, name, def).trim_end_matches('/').to_string();
    if !base.starts_with("https://") & !base.starts_with("http://") {
        return Err(format!("{name} 须为 http(s):// 开头（实际 {base:?}）"));
    }
    if base.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("{name} 含空白或控制字符（实际 {base:?}）"));
    }
    Ok(base)
}

fn rr3_first(get: &impl Fn(&str) -> Option<String>, names: &[&str]) -> Option<String> {
    for n in names {
        if let Some(v) = rr3_val(get, n) {
            return Some(v);
        }
    }
    None
}

fn rr3_need_key(
    get: &impl Fn(&str) -> Option<String>,
    names: &[&str],
    label: &str,
) -> Result<String, String> {
    rr3_first(get, names).ok_or_else(|| {
        format!(
            "缺少 {label} 密钥：请设置环境变量 {}（值不打印）",
            names.join(" 或 ")
        )
    })
}

fn rr3_tok_bad(tok: &str) -> bool {
    (tok.len() > 128) | !tok.is_ascii() | tok.chars().any(char::is_control)
}

fn rr3_token(get: &impl Fn(&str) -> Option<String>) -> Result<Option<String>, String> {
    let Some(tok) = rr3_val(get, "RR3_GATEWAY_TOKEN") else {
        return Ok(None);
    };
    if rr3_tok_bad(&tok) {
        return Err("RR3_GATEWAY_TOKEN 须 ≤128 字节可打印 ASCII".to_string());
    }
    Ok(Some(tok))
}

fn rr3_wake_cfg() -> Rr3WakeCfg {
    Rr3WakeCfg {
        enable: true,
        phrases: vec!["你好洛克".to_string()],
        ack: RR3_WAKE_ACK_DEFAULT.to_string(),
        followup_ms: RR3_WAKE_FOLLOWUP_DEFAULT_MS,
    }
}

pub fn rr3_cfg_load() -> Result<Rr3GwCfg, String> {
    rr3_cfg_parse(|k| std::env::var(k).ok())
}

fn rr3_ep_asr(get: &impl Fn(&str) -> Option<String>) -> Result<Rr3Ep, String> {
    let keys = [
        "RR3_GATEWAY_ASR_KEY",
        "RR3_GATEWAY_SILICONFLOW_KEY",
        "RR3_CLOUD_API_KEY",
    ];
    Ok(Rr3Ep {
        base: rr3_base(get, "RR3_GATEWAY_ASR_BASE", RR3_ASR_BASE_DEF)?,
        model: rr3_env_or(get, "RR3_GATEWAY_ASR_MODEL", RR3_ASR_MODEL_DEF),
        key: rr3_need_key(get, &keys, "ASR")?,
    })
}

fn rr3_ep_tts(get: &impl Fn(&str) -> Option<String>) -> Result<Rr3Ep, String> {
    let keys = [
        "RR3_GATEWAY_TTS_KEY",
        "RR3_GATEWAY_ASR_KEY",
        "RR3_GATEWAY_SILICONFLOW_KEY",
        "RR3_CLOUD_API_KEY",
    ];
    Ok(Rr3Ep {
        base: rr3_base(get, "RR3_GATEWAY_TTS_BASE", RR3_TTS_BASE_DEF)?,
        model: rr3_env_or(get, "RR3_GATEWAY_TTS_MODEL", RR3_TTS_MODEL_DEF),
        key: rr3_need_key(get, &keys, "TTS")?,
    })
}

fn rr3_ep_llm(get: &impl Fn(&str) -> Option<String>) -> Result<Rr3Ep, String> {
    let keys = ["RR3_GATEWAY_LLM_KEY", "RR3_CLOUD_API_KEY"];
    Ok(Rr3Ep {
        base: rr3_base(get, "RR3_GATEWAY_LLM_BASE", RR3_LLM_BASE_DEF)?,
        model: rr3_env_or(get, "RR3_GATEWAY_LLM_MODEL", RR3_LLM_MODEL_DEF),
        key: rr3_need_key(get, &keys, "LLM")?,
    })
}

pub fn rr3_cfg_parse(get: impl Fn(&str) -> Option<String>) -> Result<Rr3GwCfg, String> {
    Ok(Rr3GwCfg {
        listen: rr3_env_or(&get, "RR3_GATEWAY_ADDR", RR3_LISTEN_DEF),
        token: rr3_token(&get)?,
        asr: rr3_ep_asr(&get)?,
        tts: rr3_ep_tts(&get)?,
        llm: rr3_ep_llm(&get)?,
        wake: rr3_wake_cfg(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn defaults_and_fallback() {
        let cfg = rr3_cfg_parse(env_of(&[("RR3_CLOUD_API_KEY", "sk-common")])).unwrap();
        assert_eq!(cfg.listen, "0.0.0.0:8765");
        assert_eq!(cfg.asr.base, "https://api.siliconflow.cn");
        assert_eq!(cfg.llm.base, "https://api.deepseek.com/v1");
        assert_eq!(cfg.asr.key, "sk-common");
        assert_eq!(cfg.tts.key, "sk-common");
        assert_eq!(cfg.llm.key, "sk-common");
        assert!(cfg.wake.enable && cfg.wake.phrases == ["你好洛克"]);
        assert!(cfg.token.is_none());
    }

    #[test]
    fn explicit_keys_and_errors() {
        let cfg = rr3_cfg_parse(env_of(&[
            ("RR3_GATEWAY_ASR_KEY", "sk-a"),
            ("RR3_GATEWAY_LLM_KEY", "sk-l"),
            ("RR3_GATEWAY_TTS_KEY", "sk-t"),
            ("RR3_GATEWAY_ADDR", "127.0.0.1:9000"),
            ("RR3_GATEWAY_TOKEN", "tok-123"),
            ("RR3_GATEWAY_ASR_BASE", "https://asr.example/"),
        ]))
        .unwrap();
        assert_eq!(cfg.asr.key, "sk-a");
        assert_eq!(cfg.tts.key, "sk-t");
        assert_eq!(cfg.llm.key, "sk-l");
        assert_eq!(cfg.listen, "127.0.0.1:9000");
        assert_eq!(cfg.token.as_deref(), Some("tok-123"));
        assert_eq!(cfg.asr.base, "https://asr.example");
        let dbg = format!("{cfg:?}");
        assert!(
            !dbg.contains("sk-a")
                & !dbg.contains("sk-l")
                & !dbg.contains("sk-t")
                & !dbg.contains("tok-123"),
            "{dbg}"
        );
        let e = rr3_cfg_parse(env_of(&[])).unwrap_err();
        assert!(
            e.contains("RR3_GATEWAY_ASR_KEY") && e.contains("缺少"),
            "{e}"
        );
        let e = rr3_cfg_parse(env_of(&[
            ("RR3_CLOUD_API_KEY", "k"),
            ("RR3_GATEWAY_ASR_BASE", "ftp://bad"),
        ]))
        .unwrap_err();
        assert!(
            e.contains("RR3_GATEWAY_ASR_BASE") && e.contains("http(s)"),
            "{e}"
        );
        let e = rr3_cfg_parse(env_of(&[
            ("RR3_CLOUD_API_KEY", "k"),
            ("RR3_GATEWAY_ASR_BASE", "https://bad host"),
        ]))
        .unwrap_err();
        assert!(
            e.contains("RR3_GATEWAY_ASR_BASE") && e.contains("空白"),
            "{e}"
        );
        let e = rr3_cfg_parse(env_of(&[
            ("RR3_CLOUD_API_KEY", "k"),
            ("RR3_GATEWAY_TOKEN", "含中文"),
        ]))
        .unwrap_err();
        assert!(e.contains("RR3_GATEWAY_TOKEN"), "{e}");
    }
}
