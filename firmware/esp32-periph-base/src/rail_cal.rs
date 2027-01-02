// SPDX-License-Identifier: Apache-2.0
//! 5V 轨标定表（S07-A）：数据驱动接闸开关的唯一形状与装载核（两板同件复用）。
//!
//! 契约 schema v1 钉死（S12 只换值不改形），严格 JSON，未知键/缺键/类型错/越界一律拒：
//! `{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4600,"severe_mv":4400}`
//! fail-closed：表缺/坏表 → 返回 `None`/`Err`，调用方按未武装处理并点名；合法表 → 可武装
//! （接闸开关由数据驱动，`board.rs` 的 `RAIL_GATE_ARMED=false` 退化为"无表缺省"）。
//! 本文件被 `esp32-periph-base` 与 `pi-periph-base` 以 `#[path]` 同件复用，不抄第二份。

use crate::log::rr3_warn;
use serde_json::Value;

/// 标定表契约 schema 版本（形状漂移即拒）。
pub const RR3_RAIL_CAL_SCHEMA: &str = "rr3.rail_cal.v1";
/// 阈值合理带下界（mV；5V 轨标定范围，越界视为坏表）。
pub const RR3_RAIL_CAL_MV_MIN: u16 = 3_000;
/// 阈值合理带上界（mV）。
pub const RR3_RAIL_CAL_MV_MAX: u16 = 6_000;
/// 分压比分子/分母合理上界（防荒唐比值）。
pub const RR3_RAIL_CAL_DIV_MAX: u32 = 100;
/// 合法键全集（v1 精确五键；未知键与缺键都拒）。
const RR3_RAIL_CAL_KEYS: [&str; 5] = [
    "schema",
    "divider_num",
    "divider_den",
    "mild_mv",
    "severe_mv",
];
/// 编译期注入源标签（espidf 档 build.rs 从 `RR3_ESP32_RAIL_CAL` 读文件注入）。
const RR3_RAIL_CAL_SRC: &str = "RR3_ESP32_RAIL_CAL（编译期注入）";

/// 合法标定表（v1）：分压比 + 双阈值（severe < mild）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rr3RailCal {
    /// 分压比分子：轨压 mV = 引脚 mV × NUM / DEN。
    pub divider_num: u32,
    /// 分压比分母。
    pub divider_den: u32,
    /// 轻度欠压阈值（mV）。
    pub mild_mv: u16,
    /// 重度欠压阈值（mV；须 < mild_mv）。
    pub severe_mv: u16,
}

/// 文本 → 标定表（严格 schema v1；任何漂移/越界即 Err 并点名）。
pub fn rr3_rail_cal_parse(text: &str) -> Result<Rr3RailCal, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("轨压标定表 JSON 解析失败: {e}"))?;
    let obj = rr3_rail_cal_obj(&v)?;
    rr3_rail_cal_check(obj)?;
    let cal = rr3_rail_cal_fields(obj)?;
    rr3_rail_cal_bounds(&cal).map(|_| cal)
}

/// 顶层须为 JSON 对象。
fn rr3_rail_cal_obj(v: &Value) -> Result<&serde_json::Map<String, Value>, String> {
    v.as_object()
        .ok_or_else(|| format!("轨压标定表顶层须为 JSON 对象，收到 {v}"))
}

/// 精确键集校验：未知键/缺键任一命中即点名拒。
fn rr3_rail_cal_check(obj: &serde_json::Map<String, Value>) -> Result<(), String> {
    let unknown = rr3_rail_cal_unknown(obj).map(|k| {
        format!(
            "轨压标定表未知键 {k:?}（schema v1 只认 {}）",
            RR3_RAIL_CAL_KEYS.join("/")
        )
    });
    let missing = rr3_rail_cal_missing(obj).map(|k| format!("轨压标定表缺键 {k}"));
    unknown
        .or(missing)
        .map_or(Ok(()), Err)
        .and_then(|_| rr3_rail_cal_schema(obj))
}

/// 首个未知键（没有则 None）。
fn rr3_rail_cal_unknown(obj: &serde_json::Map<String, Value>) -> Option<&str> {
    obj.keys()
        .find(|k| !RR3_RAIL_CAL_KEYS.contains(&k.as_str()))
        .map(String::as_str)
}

/// 首个缺失键（没有则 None）。
fn rr3_rail_cal_missing(obj: &serde_json::Map<String, Value>) -> Option<&'static str> {
    RR3_RAIL_CAL_KEYS
        .iter()
        .copied()
        .find(|k| !obj.contains_key(*k))
}

/// schema 版本逐字判等（形状漂移即拒）。
fn rr3_rail_cal_schema(obj: &serde_json::Map<String, Value>) -> Result<(), String> {
    let got = obj
        .get("schema")
        .and_then(Value::as_str)
        .unwrap_or("<非字符串>");
    (got == RR3_RAIL_CAL_SCHEMA)
        .then_some(())
        .ok_or_else(|| format!("轨压标定表 schema 须为 {RR3_RAIL_CAL_SCHEMA}，收到 {got:?}"))
}

/// 四数值键落位（缺键/类型错已在 validate/取值点逐键点名）。
fn rr3_rail_cal_fields(obj: &serde_json::Map<String, Value>) -> Result<Rr3RailCal, String> {
    Ok(Rr3RailCal {
        divider_num: rr3_cal_u32(obj, "divider_num")?,
        divider_den: rr3_cal_u32(obj, "divider_den")?,
        mild_mv: rr3_cal_u16(obj, "mild_mv")?,
        severe_mv: rr3_cal_u16(obj, "severe_mv")?,
    })
}

/// 非负整数键 → u32（类型错点名原值）。
fn rr3_cal_u32(obj: &serde_json::Map<String, Value>, key: &str) -> Result<u32, String> {
    obj.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| {
            format!(
                "轨压标定表 {key} 须为非负整数（u32），收到 {:?}",
                obj.get(key)
            )
        })
}

/// 非负整数键 → u16（越界点名原值）。
fn rr3_cal_u16(obj: &serde_json::Map<String, Value>, key: &str) -> Result<u16, String> {
    rr3_cal_u32(obj, key)
        .and_then(|n| u16::try_from(n).map_err(|_| format!("轨压标定表 {key} 超出 u16 范围: {n}")))
}

/// 数值域检查（分压比 1..=100；双阈值落在 3000..=6000；severe < mild）。
fn rr3_rail_cal_bounds(cal: &Rr3RailCal) -> Result<(), String> {
    rr3_rail_cal_range("divider_num", cal.divider_num, 1, RR3_RAIL_CAL_DIV_MAX)
        .and_then(|_| rr3_rail_cal_range("divider_den", cal.divider_den, 1, RR3_RAIL_CAL_DIV_MAX))
        .and_then(|_| {
            rr3_rail_cal_range(
                "mild_mv",
                u32::from(cal.mild_mv),
                u32::from(RR3_RAIL_CAL_MV_MIN),
                u32::from(RR3_RAIL_CAL_MV_MAX),
            )
        })
        .and_then(|_| {
            rr3_rail_cal_range(
                "severe_mv",
                u32::from(cal.severe_mv),
                u32::from(RR3_RAIL_CAL_MV_MIN),
                u32::from(RR3_RAIL_CAL_MV_MAX),
            )
        })
        .and_then(|_| rr3_rail_cal_order(cal))
}

/// 通用闭区间检查（越界点名键名/原值/区间）。
fn rr3_rail_cal_range(key: &str, v: u32, lo: u32, hi: u32) -> Result<(), String> {
    (lo..=hi).contains(&v).then_some(()).ok_or_else(|| {
        format!("轨压标定表 {key}={v} 越界，须在 {lo}..={hi}（阈值/分压比越界即拒装）")
    })
}

/// 双阈值次序：severe 必须严格小于 mild（相等则 mild 档不可达）。
fn rr3_rail_cal_order(cal: &Rr3RailCal) -> Result<(), String> {
    (cal.severe_mv < cal.mild_mv).then_some(()).ok_or_else(|| {
        format!(
            "轨压标定表阈值倒挂: severe={}mV 必须 < mild={}mV",
            cal.severe_mv, cal.mild_mv
        )
    })
}

/// 接闸开关：有合法表 → 武装；无表 → 回落 `no_table_default`（`board.rs` 的
/// `RAIL_GATE_ARMED=false`，与现状等价、零回归）。
pub fn rr3_rail_cal_armed(cal: Option<&Rr3RailCal>, no_table_default: bool) -> bool {
    cal.map_or(no_table_default, |_| true)
}

/// 双阈值：有合法表取表值，否则回落板侧缺省常量。
pub fn rr3_rail_cal_limits(cal: Option<&Rr3RailCal>, def_mild: u16, def_severe: u16) -> (u16, u16) {
    cal.map_or((def_mild, def_severe), |c| (c.mild_mv, c.severe_mv))
}

/// 分压比：有合法表取表值，否则回落板侧缺省常量。
pub fn rr3_rail_cal_divider(cal: Option<&Rr3RailCal>, def_num: u32, def_den: u32) -> (u32, u32) {
    cal.map_or((def_num, def_den), |c| (c.divider_num, c.divider_den))
}

/// 装载结果点名：表缺/坏表 → None 并打一行原因；合法 → Some 并打生效值。
pub fn rr3_rail_cal_text(text: Option<&str>, label: &str) -> Option<Rr3RailCal> {
    let Some(text) = text else {
        rr3_warn(
            "rail-cal",
            &format!("{label} 标定表缺 → 不武装（fail-closed）"),
        );
        return None;
    };
    match rr3_rail_cal_parse(text) {
        Ok(cal) => {
            rr3_warn(
                "rail-cal",
                &format!(
                    "{label} 标定表装载 ✓ 分压 {}:{} mild={}mV severe={}mV → 可武装",
                    cal.divider_num, cal.divider_den, cal.mild_mv, cal.severe_mv
                ),
            );
            Some(cal)
        }
        Err(e) => {
            rr3_warn(
                "rail-cal",
                &format!("{label} 标定表拒装（{e}）→ 不武装（fail-closed）"),
            );
            None
        }
    }
}

/// espidf 档装载：build.rs 从 `RR3_ESP32_RAIL_CAL` 路径注入的编译期文本；
/// 未注入（空串）按表缺处理 → 不武装（与现状等价）。
pub fn rr3_rail_cal_load() -> Option<Rr3RailCal> {
    let text = option_env!("RR3_RAIL_CAL_TEXT").unwrap_or("");
    let present = (!text.trim().is_empty()).then_some(text);
    rr3_rail_cal_text(present, RR3_RAIL_CAL_SRC)
}

#[cfg(test)]
mod tests {
    use super::*;
    use periph_mech::periph_core::rr3_servo_gate;
    use periph_mech::rail_judge::RailTier;

    const GOOD: &str = r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4600,"severe_mv":4400}"#;

    /// 正例：合法表解析成功并驱动武装开关/阈值/分压比。
    #[test]
    fn cal_valid_arms_gate() {
        let cal = rr3_rail_cal_parse(GOOD).expect("合法表必须解析成功");
        assert_eq!(
            cal,
            Rr3RailCal {
                divider_num: 2,
                divider_den: 1,
                mild_mv: 4600,
                severe_mv: 4400,
            }
        );
        assert!(
            rr3_rail_cal_armed(Some(&cal), false),
            "合法表 + 无表缺省 false → 可武装"
        );
        assert_eq!(rr3_rail_cal_limits(Some(&cal), 1, 2), (4600, 4400));
        assert_eq!(rr3_rail_cal_divider(Some(&cal), 1, 1), (2, 1));
        assert!(rr3_rail_cal_text(Some(GOOD), "test").is_some());
    }

    /// 负例（S07-A 判据 1）：无标定表 → 不武装，且阈值/分压比回落现状缺省（零回归）。
    #[test]
    fn cal_absent_unarmed() {
        assert!(
            !rr3_rail_cal_armed(None, false),
            "无表 + 缺省 false → 不武装"
        );
        assert!(rr3_rail_cal_text(None, "test").is_none());
        assert_eq!(rr3_rail_cal_limits(None, 4600, 4400), (4600, 4400));
        assert_eq!(rr3_rail_cal_divider(None, 2, 1), (2, 1));
    }

    /// 负例（S07-A 判据 3）：坏表（缺键/未知键/形状漂移/越界/倒挂）→ 拒装不武装并点名。
    #[test]
    fn cal_bad_tables_fail_closed() {
        let bad = [
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4600}"#,
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4600,"severe_mv":4400,"extra":1}"#,
            r#"{"schema":"rr3.rail_cal.v2","divider_num":2,"divider_den":1,"mild_mv":4600,"severe_mv":4400}"#,
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4400,"severe_mv":4400}"#,
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":6500,"severe_mv":4400}"#,
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":0,"mild_mv":4600,"severe_mv":4400}"#,
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4600,"severe_mv":2000}"#,
            r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":"4600","severe_mv":4400}"#,
            r#"[1,2,3]"#,
            r#"not-json"#,
        ];
        for text in bad {
            let e = rr3_rail_cal_parse(text).expect_err(text);
            assert!(e.contains("轨压标定表"), "{e}");
            assert!(
                rr3_rail_cal_text(Some(text), "test").is_none(),
                "坏表必须拒装不武装: {text}"
            );
        }
        assert!(
            rr3_rail_cal_parse(bad[0]).unwrap_err().contains("缺键"),
            "缺键点名"
        );
        assert!(
            rr3_rail_cal_parse(bad[1]).unwrap_err().contains("未知键"),
            "未知键点名"
        );
        assert!(
            rr3_rail_cal_parse(bad[3]).unwrap_err().contains("倒挂"),
            "阈值倒挂点名"
        );
    }

    /// 正反例（S07-A 判据 2）：武装态 severe 拒动、mild/ok 放行；未武装态只观测不拒动。
    #[test]
    fn gate_armed_vs_unarmed_tiers() {
        let cal = rr3_rail_cal_parse(GOOD).expect("合法表");
        let armed = rr3_rail_cal_armed(Some(&cal), false);
        let e =
            rr3_servo_gate(armed, RailTier::Severe, "pan", 90).expect_err("武装 + severe 必须拒动");
        assert!(e.contains("重度欠压") && e.contains("拒收"), "{e}");
        assert!(
            rr3_servo_gate(armed, RailTier::Mild, "pan", 90).is_ok(),
            "武装 + mild 放行（降级不拒动）"
        );
        assert!(
            rr3_servo_gate(armed, RailTier::Ok, "pan", 90).is_ok(),
            "武装 + ok 放行"
        );

        let unarmed = rr3_rail_cal_armed(None, false);
        assert!(!unarmed);
        assert!(
            rr3_servo_gate(unarmed, RailTier::Severe, "pan", 90).is_ok(),
            "未武装 + severe 只观测不拒动"
        );
        assert!(rr3_servo_gate(unarmed, RailTier::Mild, "pan", 90).is_ok());
        assert!(rr3_servo_gate(unarmed, RailTier::Ok, "pan", 90).is_ok());
    }
}
