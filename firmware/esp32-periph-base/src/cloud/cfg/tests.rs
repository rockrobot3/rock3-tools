// SPDX-License-Identifier: Apache-2.0
//! 云配置解析/口径/事务回滚单测（自 `cfg.rs` 拆出，保持单文件 400 行管理档）。

use std::collections::HashMap;

use super::fields::{rr3_cloud_body, rr3_cloud_check, Rr3CloudWrite, Rr3LlmMode};
use super::store::{rr3_store_apply, rr3_store_plan, Rr3Kv, Rr3Op};
use super::*;

fn body(v: Value) -> Vec<u8> {
    v.to_string().into_bytes()
}

fn write_base() -> Rr3CloudWrite {
    Rr3CloudWrite {
        base: Some("https://api.example.com".into()),
        model: Some("tts-1".into()),
        voice: Some("alloy".into()),
        key: None,
        asr_model: None,
        llm_model: None,
        llm_base: None,
        llm_key: None,
        llm_mode: None,
        clear_tts_key: false,
        clear_llm_key: false,
    }
}

struct MemKv {
    map: HashMap<String, String>,
    fail_at: Option<usize>,
    calls: usize,
}

impl MemKv {
    fn new(pairs: &[(&str, &str)]) -> Self {
        Self {
            map: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            fail_at: None,
            calls: 0,
        }
    }
    fn tick(&mut self) -> Result<(), i32> {
        let cur = self.calls;
        self.calls += 1;
        if self.fail_at == Some(cur) {
            return Err(-2);
        }
        Ok(())
    }
}

impl Rr3Kv for MemKv {
    fn rr3_get(&self, key: &str, _max: usize) -> Option<String> {
        self.map.get(key).cloned()
    }
    fn rr3_set(&mut self, key: &str, val: &str) -> Result<(), i32> {
        self.tick()?;
        self.map.insert(key.to_string(), val.to_string());
        Ok(())
    }
    fn rr3_del(&mut self, key: &str) -> Result<(), i32> {
        self.tick()?;
        self.map.remove(key);
        Ok(())
    }
}

#[test]
fn cloud_summary_has_no_secret() {
    let s = rr3_cloud_json();
    assert!(s.contains("\"ok\":true"));
    assert!(s.contains("\"key_set\""));
    assert!(s.contains("\"llm_base_source\""));
    assert!(s.contains("\"llm_key_effective\""));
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
        "llm_base_mode": "override",
        "llm_key": "sk-llm",
    }));
    let c = rr3_cloud_body(&b).unwrap();
    assert_eq!(c.base.as_deref(), Some("https://api.example.com"));
    assert!(c.key.is_none(), "key 缺席＝保留旧值");
    assert_eq!(c.asr_model.as_deref(), Some("sensevoice"));
    assert_eq!(c.llm_model.as_deref(), Some("chat-1"));
    assert_eq!(c.llm_base.as_deref(), Some("https://api.example.com/v1"));
    assert_eq!(c.llm_key.as_deref(), Some("sk-llm"));
    assert!(c.llm_mode == Some(Rr3LlmMode::Override));
    let llm_only = rr3_cloud_body(&body(serde_json::json!({
        "llm_model": "chat-2", "llm_base": "https://llm.example.com/v1",
        "llm_base_mode": "override"
    })))
    .unwrap();
    assert!(llm_only.base.is_none() && llm_only.llm_model.is_some());
    assert!(matches!(rr3_cloud_body(b"{}"), Err(e) if e.contains("缺少")));
    assert!(matches!(rr3_cloud_body(b"not json"), Err(e) if e.contains("JSON")));
    let bad = body(serde_json::json!({
        "base": "https://a", "model": "m", "voice": "v", "asr_model": 1,
    }));
    assert!(matches!(rr3_cloud_body(&bad), Err(e) if e.contains("非串")));
}

#[test]
fn cloud_mode_rules() {
    let bare = body(serde_json::json!({
        "llm_model": "chat-1", "llm_base": "https://llm.example.com/v1"
    }));
    assert!(matches!(rr3_cloud_body(&bare), Err(e) if e.contains("llm_base_mode=override")));
    let inh = body(serde_json::json!({"llm_model": "chat-1", "llm_base_mode": "inherit"}));
    let c = rr3_cloud_body(&inh).unwrap();
    assert!(c.llm_mode == Some(Rr3LlmMode::Inherit) && c.llm_base.is_none());
    let clash = body(serde_json::json!({"llm_base_mode": "inherit", "llm_base": "https://x"}));
    assert!(matches!(rr3_cloud_body(&clash), Err(e) if e.contains("互斥")));
    let miss = body(serde_json::json!({"llm_model": "chat-1", "llm_base_mode": "override"}));
    assert!(matches!(rr3_cloud_body(&miss), Err(e) if e.contains("须含 llm_base")));
    let badmode = body(serde_json::json!({"llm_base_mode": "auto"}));
    assert!(matches!(rr3_cloud_body(&badmode), Err(e) if e.contains("只认")));
    let clear_alias = body(serde_json::json!({"clear_llm_base": true}));
    let c = rr3_cloud_body(&clear_alias).unwrap();
    assert!(c.llm_mode == Some(Rr3LlmMode::Inherit));
    let clear_clash = body(serde_json::json!({
        "llm_base_mode": "override", "clear_llm_base": true
    }));
    assert!(matches!(rr3_cloud_body(&clear_clash), Err(e) if e.contains("互斥")));
}

#[test]
fn cloud_clear_key_rules() {
    let keep_blank = body(serde_json::json!({"key": "", "clear_tts_key": false}));
    let c = rr3_cloud_body(&keep_blank).unwrap();
    assert!(c.key.is_none(), "空白 key 归一为保留");
    let clash = body(serde_json::json!({"clear_tts_key": true, "key": "sk-x"}));
    assert!(matches!(rr3_cloud_body(&clash), Err(e) if e.contains("互斥")));
    let standalone = rr3_cloud_body(&body(serde_json::json!({"clear_tts_key": true}))).unwrap();
    assert!(standalone.clear_tts_key && standalone.base.is_none());
    let badbool = body(serde_json::json!({"clear_llm_key": "yes"}));
    assert!(matches!(rr3_cloud_body(&badbool), Err(e) if e.contains("布尔")));
    let llm_clash = body(serde_json::json!({"clear_llm_key": true, "llm_key": "sk-y"}));
    assert!(matches!(rr3_cloud_body(&llm_clash), Err(e) if e.contains("互斥")));
}

#[test]
fn cloud_rej_values() {
    let ok = write_base();
    assert_eq!(rr3_cloud_check(&ok), Ok(()));
    let empty_model = Rr3CloudWrite {
        model: Some(String::new()),
        ..write_base()
    };
    assert!(rr3_cloud_check(&empty_model).unwrap_err().contains("形制"));
    let http = Rr3CloudWrite {
        base: Some("http://a".into()),
        ..write_base()
    };
    assert!(rr3_cloud_check(&http).unwrap_err().contains("形制"));
    let long_model = Rr3CloudWrite {
        model: Some("m".repeat(MAX_MODEL + 1)),
        ..write_base()
    };
    assert!(rr3_cloud_check(&long_model).unwrap_err().contains("形制"));
    let empty_asr = Rr3CloudWrite {
        asr_model: Some(String::new()),
        ..write_base()
    };
    assert!(rr3_cloud_check(&empty_asr).unwrap_err().contains("形制"));
}

#[test]
fn cloud_llm_view_inherit_override() {
    assert_eq!(
        rr3_llm_view("https://api.example.com", "https://llm/v1"),
        ("https://llm/v1".into(), "override")
    );
    assert_eq!(
        rr3_llm_view("https://api.example.com", ""),
        ("https://api.example.com/v1".into(), "inherit")
    );
    assert_eq!(rr3_llm_view("", ""), (String::new(), "inherit"));
}

#[test]
fn cloud_tx_plan_inherit_clear() {
    let mut req = write_base();
    req.base = Some("https://new.example.com/v1".into());
    req.llm_model = Some("chat-2".into());
    req.llm_mode = Some(Rr3LlmMode::Inherit);
    req.clear_tts_key = true;
    let ops = rr3_store_plan(&req);
    let mut kv = MemKv::new(&[
        ("tts.base", "https://old/v1"),
        ("tts.model", "m0"),
        ("tts.key", "sk-old"),
        ("cloud.key", "sk-old"),
        ("llm.base", "https://llm/v1"),
        ("llm.key", "sk-llm"),
    ]);
    rr3_store_apply(&mut kv, &ops).unwrap();
    assert_eq!(
        kv.map.get("tts.base").map(String::as_str),
        Some("https://new.example.com/v1")
    );
    assert_eq!(kv.map.get("llm.model").map(String::as_str), Some("chat-2"));
    assert!(
        !kv.map.contains_key("llm.base"),
        "inherit 须清除自有 LLM base"
    );
    assert!(!kv.map.contains_key("tts.key") && !kv.map.contains_key("cloud.key"));
    assert_eq!(kv.map.get("llm.key").map(String::as_str), Some("sk-llm"));
    let mut req2 = write_base();
    req2.llm_model = Some("chat-2".into());
    req2.llm_base = Some("https://llm2/v1".into());
    req2.llm_mode = Some(Rr3LlmMode::Override);
    req2.clear_llm_key = true;
    let ops2 = rr3_store_plan(&req2);
    rr3_store_apply(&mut kv, &ops2).unwrap();
    assert_eq!(
        kv.map.get("llm.base").map(String::as_str),
        Some("https://llm2/v1")
    );
    assert!(!kv.map.contains_key("llm.key"));
}

#[test]
fn cloud_tx_rollback_mid_fail() {
    let initial = [
        ("tts.base", "https://old/v1"),
        ("tts.model", "old-m"),
        ("tts.voice", "old-v"),
        ("tts.key", "old-key"),
        ("llm.base", "https://llm-old/v1"),
    ];
    let mut req = write_base();
    req.base = Some("https://new/v1".into());
    req.model = Some("new-m".into());
    req.voice = Some("new-v".into());
    req.clear_tts_key = true;
    req.llm_model = Some("new-llm".into());
    req.llm_mode = Some(Rr3LlmMode::Inherit);
    let ops = rr3_store_plan(&req);
    assert!(ops.len() > 6, "写+删混合操作表");
    let mut kv = MemKv::new(&initial);
    kv.fail_at = Some(4);
    let e = rr3_store_apply(&mut kv, &ops).unwrap_err();
    assert_eq!(e, -2);
    for (k, v) in initial {
        assert_eq!(
            kv.map.get(k).map(String::as_str),
            Some(v),
            "回滚后 {k} 须还原"
        );
    }
    assert!(!kv.map.contains_key("tts.key") || kv.map["tts.key"] == "old-key");
    let mut kv_ok = MemKv::new(&initial);
    rr3_store_apply(&mut kv_ok, &ops).unwrap();
    assert_eq!(
        kv_ok.map.get("tts.base").map(String::as_str),
        Some("https://new/v1")
    );
}

#[test]
fn cloud_partial_keeps_old() {
    let req = Rr3CloudWrite {
        base: None,
        model: None,
        voice: None,
        key: None,
        asr_model: None,
        llm_model: Some("chat-9".into()),
        llm_base: None,
        llm_key: None,
        llm_mode: Some(Rr3LlmMode::Inherit),
        clear_tts_key: false,
        clear_llm_key: false,
    };
    let ops = rr3_store_plan(&req);
    let mut kv = MemKv::new(&[
        ("tts.base", "https://old/v1"),
        ("tts.model", "old-m"),
        ("tts.voice", "old-v"),
        ("tts.key", "sk-old"),
        ("llm.base", "https://llm/v1"),
    ]);
    rr3_store_apply(&mut kv, &ops).unwrap();
    assert_eq!(
        kv.map.get("tts.base").map(String::as_str),
        Some("https://old/v1")
    );
    assert_eq!(kv.map.get("tts.model").map(String::as_str), Some("old-m"));
    assert_eq!(kv.map.get("tts.voice").map(String::as_str), Some("old-v"));
    assert_eq!(kv.map.get("tts.key").map(String::as_str), Some("sk-old"));
    assert_eq!(kv.map.get("llm.model").map(String::as_str), Some("chat-9"));
    assert!(
        !kv.map.contains_key("llm.base"),
        "显式 inherit 清自有 LLM base"
    );
}

#[test]
fn cloud_lock_serializes() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CUR: AtomicUsize = AtomicUsize::new(0);
    static MAX: AtomicUsize = AtomicUsize::new(0);
    let mut hs = Vec::new();
    for _ in 0..4 {
        hs.push(std::thread::spawn(|| {
            rr3_cloud_locked(|| {
                let n = CUR.fetch_add(1, Ordering::SeqCst) + 1;
                MAX.fetch_max(n, Ordering::SeqCst);
                std::thread::yield_now();
                CUR.fetch_sub(1, Ordering::SeqCst);
            });
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(MAX.load(Ordering::SeqCst), 1, "读写共用锁须串行化");
}

#[test]
fn cloud_tx_ops_have_no_blank() {
    let mut req = write_base();
    req.key = Some("sk-new".into());
    req.llm_model = Some("chat".into());
    let ops = rr3_store_plan(&req);
    assert!(ops.iter().all(|op| match op {
        Rr3Op::Set(k, _) | Rr3Op::Del(k) => !k.is_empty(),
    }));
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
