// SPDX-License-Identifier: Apache-2.0
//! 板侧统一日志 facade（U25）：uptime ts/level/component/boot_id/脱敏走共享契约。
//!
//! 纯 UART 启动兜底（boot 标记/致命 halt 行）保留裸 `println!`；其余运行期输出
//! 经本件过滤与组装，与 host 日志同一行形制。级别门槛取编译期 `RR3_LOG_LEVEL`。

use std::sync::OnceLock;

use esp_idf_sys::esp_timer_get_time;

static BOOT_ID: OnceLock<String> = OnceLock::new();

fn boot_id() -> &'static str {
    BOOT_ID.get_or_init(|| format!("{:08x}", crate::state::esp_random_u32()))
}

fn uptime_label(us: i64) -> String {
    let ms = us.max(0) as u64 / 1_000;
    format!("+{}.{:03}s", ms / 1_000, ms % 1_000)
}

fn now_label() -> String {
    // SAFETY：esp_timer_get_time 是无参只读 IDF 单调时钟读取，任意上下文可调用。
    uptime_label(unsafe { esp_timer_get_time() })
}

fn min_level() -> &'static str {
    rr_periph_proto::rr3_level_min(option_env!("RR3_LOG_LEVEL"))
}

pub(crate) fn rr3_log(level: &str, component: &str, msg: &str) {
    if !rr_periph_proto::rr3_level_ok(min_level(), level) {
        return;
    }
    let line = rr_periph_proto::rr3_log_line(&now_label(), level, component, boot_id(), msg);
    crate::log_ring::rr3_log_ring_add(&line);
    println!("{line}");
}

pub(crate) fn rr3_info(component: &str, msg: &str) {
    rr3_log("INFO", component, msg);
}

pub(crate) fn rr3_warn(component: &str, msg: &str) {
    rr3_log("WARN", component, msg);
}

#[cfg(test)]
mod tests {
    use super::uptime_label;

    #[test]
    fn uptime_shape() {
        assert_eq!(uptime_label(0), "+0.000s");
        assert_eq!(uptime_label(1_250_000), "+1.250s");
        assert_eq!(uptime_label(-5), "+0.000s");
    }
}
