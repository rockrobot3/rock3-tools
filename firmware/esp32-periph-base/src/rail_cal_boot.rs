// SPDX-License-Identifier: Apache-2.0
//! 轨压标定表编译期注入装载（espidf 档专属；解析与阈值核留在共享 `rail_cal` 原子件）。

use crate::rail_cal::{rr3_rail_cal_text, Rr3RailCal};

/// 编译期注入源标签（build.rs 从 `RR3_ESP32_RAIL_CAL` 读文件注入）。
const RR3_RAIL_CAL_SRC: &str = "RR3_ESP32_RAIL_CAL（编译期注入）";

/// espidf 档装载：build.rs 从 `RR3_ESP32_RAIL_CAL` 路径注入的编译期文本；
/// 未注入（空串）按表缺处理 → 不武装（与现状等价）。
pub fn rr3_rail_cal_load() -> Option<Rr3RailCal> {
    let text = option_env!("RR3_RAIL_CAL_TEXT").unwrap_or("");
    let present = (!text.trim().is_empty()).then_some(text);
    rr3_rail_cal_text(present, RR3_RAIL_CAL_SRC)
}
