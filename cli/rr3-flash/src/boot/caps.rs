// SPDX-License-Identifier: Apache-2.0
//! 启动能力行解析（R5-b）：`[periph] capabilities` 字段存在性与缺项点名。

use super::{json, Rr3BootEval, Value};

pub(super) fn rr3_cap_line(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|l| l.strip_prefix("[periph] capabilities "))
}

pub(super) fn rr3_cap_map(rest: &str) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    for tok in rest.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            map.insert(k.to_string(), json!(v));
        }
    }
    map
}

pub(super) fn rr3_boot_caps(text: &str) -> (serde_json::Map<String, Value>, Vec<String>) {
    let map = rr3_cap_line(text).map(rr3_cap_map).unwrap_or_default();
    let mut miss: Vec<String> = [
        "features",
        "audio.barge_in",
        "voice_local",
        "spool",
        "psram",
    ]
    .iter()
    .filter(|k| !map.contains_key(**k))
    .map(|k| (*k).to_string())
    .collect();
    if !map.contains_key("degraded") && !map.contains_key("degraded.voice_local") {
        miss.push("degraded".to_string());
    }
    (map, miss)
}

pub(super) fn rr3_cap_note(ev: &Rr3BootEval) -> String {
    if ev.missing_caps.is_empty() {
        return String::new();
    }
    format!(" 缺能力字段={}", Rr3BootEval::list(&ev.missing_caps))
}
