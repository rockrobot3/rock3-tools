// SPDX-License-Identifier: Apache-2.0
//! 启动降级登记（U26）：可选线程/服务缺席统一登记原因，禁止静默继续。
//! 必需要件（runtime/ctl/mic）失败走 halt/abort；可选件失败经 [`rr3_mark`] 登记，
//! 同时输出结构化 `RR3_BOOT_DEGRADED` 行并进入 `/api/board/health` 的
//! `degraded_runtime` 字段。

use std::sync::Mutex;

struct Rr3Deg {
    feature: &'static str,
    reason: String,
}

static ITEMS: Mutex<Vec<Rr3Deg>> = Mutex::new(Vec::new());

fn rr3_esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\\' => "\\\\".to_string(),
            '"' => "\\\"".to_string(),
            '\n' | '\r' => " ".to_string(),
            _ => c.to_string(),
        })
        .collect()
}

/// 登记一个可选件降级（同 feature 重复登记更新原因；立即打印结构化行）。
pub(crate) fn rr3_mark(feature: &'static str, reason: String) {
    let mut items = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    match items.iter_mut().find(|d| d.feature == feature) {
        Some(it) => it.reason = reason.clone(),
        None => items.push(Rr3Deg {
            feature,
            reason: reason.clone(),
        }),
    }
    drop(items);
    crate::log::rr3_warn(
        "degrade",
        &format!(
            "RR3_BOOT_DEGRADED feature={feature} reason={}",
            rr3_esc(&reason)
        ),
    );
}

/// 降级条目 JSON 数组（健康面 `degraded_runtime` 字段真值）。
pub(crate) fn rr3_json() -> String {
    let items = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    let rows: Vec<String> = items
        .iter()
        .map(|d| {
            format!(
                "{{\"feature\":\"{}\",\"reason\":\"{}\"}}",
                rr3_esc(d.feature),
                rr3_esc(&d.reason)
            )
        })
        .collect();
    format!("[{}]", rows.join(","))
}

/// 启动汇总行用（无降级打印 `none`）。
pub(crate) fn rr3_names() -> String {
    let items = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    if items.is_empty() {
        return "none".to_string();
    }
    items
        .iter()
        .map(|d| d.feature)
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn rr3_count() -> usize {
    ITEMS.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// 关键能力缺失（OTA 确认门不得放行）：cloud/playout/httpd/autonomy 任一降级。
#[cfg(any(feature = "cloud", test))]
pub(crate) fn rr3_critical() -> bool {
    let items = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    items
        .iter()
        .any(|d| matches!(d.feature, "cloud" | "playout" | "httpd" | "autonomy"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrade_mark_json_and_names() {
        rr3_mark("t_sntp", "旧原因".to_string());
        rr3_mark("t_cloud", "栈不足".to_string());
        rr3_mark("t_sntp", "更新原因".to_string());
        rr3_mark("t_esc", "a\"b".to_string());
        let j = rr3_json();
        assert!(j.contains("\"feature\":\"t_sntp\""), "{j}");
        assert!(j.contains("\"reason\":\"更新原因\""), "{j}");
        assert!(j.contains("\"feature\":\"t_cloud\""), "{j}");
        assert!(j.contains(r#""reason":"a\"b""#), "{j}");
        assert_eq!(rr3_names(), "t_sntp,t_cloud,t_esc");
        assert_eq!(rr3_count(), 3);
        assert!(!rr3_critical(), "非关键特征降级不拦 OTA 确认门");
        rr3_mark("httpd", "起栈失败".to_string());
        assert!(rr3_critical(), "关键能力降级须拦 OTA 确认门");
    }
}
