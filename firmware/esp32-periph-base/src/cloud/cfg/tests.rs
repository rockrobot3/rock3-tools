// SPDX-License-Identifier: Apache-2.0
//! 云配置解析/写入口径单测（自 `cfg.rs` 拆出，保持单文件 400 行管理档）。

use super::*;

fn body(v: Value) -> Vec<u8> {
    v.to_string().into_bytes()
}

#[test]
fn cloud_summary_has_no_secret() {
    let s = rr3_cloud_summary_json();
    assert!(s.contains("\"ok\":true"));
    assert!(s.contains("\"key_set\""));
    assert!(!s.contains("sk-"), "读回不得带密钥值");
}

#[test]
fn cloud_body_three_key() {
    let b = body(serde_json::json!({
        "base": "https://api.example.com",
        "model": "tts-1",
        "voice": "alloy",
        "asr_model": "sensevoice",
        "llm_model": "chat-1",
        "llm_base": "https://api.example.com/v1",
        "llm_key": "sk-llm",
    }));
    let c = rr3_cloud_body(&b).unwrap();
    assert_eq!(c.base.as_deref(), Some("https://api.example.com"));
    assert!(c.key.is_none(), "key 缺席＝保留旧值");
    assert_eq!(c.asr_model.as_deref(), Some("sensevoice"));
    assert_eq!(c.llm_model.as_deref(), Some("chat-1"));
    assert_eq!(c.llm_base.as_deref(), Some("https://api.example.com/v1"));
    assert_eq!(c.llm_key.as_deref(), Some("sk-llm"));
    // LLM 可独立提交，不要求 TTS 字段
    let llm_only = rr3_cloud_body(&body(serde_json::json!({
        "llm_model": "chat-2", "llm_base": "https://llm.example.com/v1"
    })))
    .unwrap();
    assert!(llm_only.base.is_none() && llm_only.llm_model.is_some());
    // 不用 unwrap_err：Rr3CloudWrite 故意不派生 Debug（key 零回显墙）。
    assert!(matches!(rr3_cloud_body(b"{}"), Err(e) if e.contains("缺少")));
    assert!(matches!(rr3_cloud_body(b"not json"), Err(e) if e.contains("JSON")));
    let bad = body(serde_json::json!({
        "base": "https://a", "model": "m", "voice": "v", "asr_model": 1,
    }));
    assert!(matches!(rr3_cloud_body(&bad), Err(e) if e.contains("非串")));
}

#[test]
fn cloud_rej_values() {
    let ok = Rr3CloudWrite {
        base: Some("https://a".into()),
        model: Some("m".into()),
        voice: Some("v".into()),
        key: None,
        asr_model: None,
        llm_model: None,
        llm_base: None,
        llm_key: None,
    };
    assert_eq!(rr3_cloud_check(&ok), Ok(()));
    let empty_asr = Rr3CloudWrite {
        asr_model: Some(String::new()),
        ..ok
    };
    assert!(rr3_cloud_check(&empty_asr).unwrap_err().contains("形制"));
    let http = Rr3CloudWrite {
        base: Some("http://a".into()),
        ..empty_asr
    };
    assert!(rr3_cloud_check(&http).unwrap_err().contains("形制"));
}

#[test]
fn say_body_bounds_text() {
    assert_eq!(
        rr3_say_body("{\"text\":\"你好\"}".as_bytes()).unwrap(),
        "你好".to_string()
    );
    assert!(rr3_say_body(br#"{"text":""}"#).is_err());
    let long = format!("{{\"text\":\"{}\"}}", "a".repeat(MAX_TEXT + 1));
    assert!(rr3_say_body(long.as_bytes()).is_err());
}

#[test]
fn url_trims_slash() {
    let cfg = Rr3CloudCfg {
        base: "https://x/".into(),
        key: String::new(),
        model: "m".into(),
        voice: "v".into(),
    };
    assert_eq!(cfg.url(), "https://x/v1/audio/speech");
}

#[test]
fn api_root_normalizes_openai_format() {
    assert_eq!(rr3_api_root("api.openai.com"), "https://api.openai.com/v1");
    assert_eq!(
        rr3_api_root("https://api.openai.com"),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        rr3_api_root("https://api.openai.com/v1/"),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        rr3_api_root("https://api.openai.com/v1/audio/speech"),
        "https://api.openai.com/v1"
    );
    assert_eq!(
        rr3_api_root("https://host/openai"),
        "https://host/openai/v1"
    );
    assert_eq!(rr3_api_root("https://host/v1beta"), "https://host/v1beta");
    assert_eq!(rr3_api_root("  "), "");
}
