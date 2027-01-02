// SPDX-License-Identifier: Apache-2.0
//! 板侧能力上报（R5-b）：启动报告与 /api/board/{state,health} 共用一份能力快照，
//! 低资源降级显式点名（voice_local=false, reason=heap_budget/spool_absent）。

use crate::log::rr3_info;
use esp_idf_sys::esp_get_free_heap_size;
use serde_json::{json, Value};

/// 本地语音最小空闲堆预算（矩阵分项投影，见 `res_gen.rs`）。
pub(crate) const RR3_VOICE_LOCAL_MIN_HEAP: usize = crate::res_gen::RR3_RES_MIN_FREE_HEAP;

/// 本地语音闭环是否满足堆门（classic 无 PSRAM 路径；不足即显式降级）。
pub(crate) fn rr3_voice_local_ok() -> bool {
    if !cfg!(feature = "voice-local") {
        return false;
    }
    if cfg!(feature = "cloud") {
        return true;
    }
    // SAFETY：无参只读的 IDF 堆账查询，不触碰 Rust 内存状态。
    let free = unsafe { esp_get_free_heap_size() } as usize;
    free >= RR3_VOICE_LOCAL_MIN_HEAP
}

fn rr3_psram_on() -> bool {
    #[cfg(feature = "cloud")]
    {
        crate::psram::rr3_psram_total() > 0
    }
    #[cfg(not(feature = "cloud"))]
    {
        false
    }
}

fn rr3_spool_on() -> bool {
    #[cfg(feature = "cloud")]
    {
        crate::spool::rr3_spool_avail()
    }
    #[cfg(not(feature = "cloud"))]
    {
        false
    }
}

fn rr3_features() -> Vec<&'static str> {
    let mut out = Vec::new();
    for (name, on) in [
        ("esp32", cfg!(feature = "esp32")),
        ("esp32s3", cfg!(feature = "esp32s3")),
        ("voice-local", cfg!(feature = "voice-local")),
        ("face", cfg!(feature = "face")),
        ("playout", cfg!(feature = "playout")),
        ("autonomy", cfg!(feature = "autonomy")),
        ("cloud", cfg!(feature = "cloud")),
        ("spk-tone", cfg!(feature = "spk-tone")),
        ("no-http", cfg!(feature = "no-http")),
    ] {
        if on {
            out.push(name);
        }
    }
    out
}

fn rr3_voice_cap() -> bool {
    if !cfg!(feature = "voice-local") {
        return false;
    }
    if cfg!(feature = "cloud") {
        return rr3_psram_on() || rr3_spool_on();
    }
    rr3_voice_local_ok()
}

/// 降级快照：无降级时为空对象；语音不可用按根因给出 reason。
fn rr3_degraded() -> Value {
    if !rr3_voice_cap() {
        let reason = if cfg!(feature = "cloud") {
            "spool_absent"
        } else if cfg!(feature = "voice-local") {
            "heap_budget"
        } else {
            "feature_disabled"
        };
        return json!({"voice_local": false, "reason": reason});
    }
    json!({})
}

/// 能力快照（boot 行 / state / health 共用，单一真源）。
pub(crate) fn rr3_caps_value() -> Value {
    json!({
        "features": rr3_features(),
        "audio": { "barge_in": false },
        "voice_local": rr3_voice_cap(),
        "spool": rr3_spool_on(),
        "psram": rr3_psram_on(),
        "degraded": rr3_degraded(),
    })
}

/// 能力 JSON 文本（供 /api/board/state 与 health 拼接）。
pub(crate) fn rr3_caps_json() -> String {
    rr3_caps_value().to_string()
}

/// 启动报告一行：能力集 + 降级原因（`rr3-flash verify-boot` 可校验字段存在）。
pub(crate) fn rr3_caps_log() {
    let features = rr3_features().join(",");
    let voice = rr3_voice_cap();
    let spool = rr3_spool_on();
    let psram = rr3_psram_on();
    let deg = rr3_degraded();
    let reason = deg.get("reason").and_then(Value::as_str).unwrap_or("none");
    if deg.as_object().is_some_and(|m| !m.is_empty()) {
        rr3_info("periph", &format!("capabilities features={features} audio.barge_in=false voice_local={voice} spool={spool} psram={psram} degraded.voice_local=false reason={reason}"));
    } else {
        rr3_info("periph", &format!("capabilities features={features} audio.barge_in=false voice_local={voice} spool={spool} psram={psram} degraded=none"));
    }
}
