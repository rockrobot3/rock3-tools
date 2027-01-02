// SPDX-License-Identifier: Apache-2.0
//! 云配置 NVS 读回/锁串行/应答边界单测（纯逻辑用例见 `tests_pure.rs`）。

use super::*;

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
