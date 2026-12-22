// SPDX-License-Identifier: Apache-2.0
//! 计划前校验（S43）：目标/模式匹配与 ESP 分区表一致性门。

use crate::err::{rr3_err, Rr3Err, RR3_TARGET};
use crate::manifest::Rr3Manifest;
use crate::targets::Rr3Target;

pub(super) fn rr3_plan_part(t: &Rr3Target, m: &Rr3Manifest, mode: &str) -> Result<(), Rr3Err> {
    if t.family == "esp32" {
        crate::part::rr3_esp_part_check(m, mode)?;
    }
    Ok(())
}

pub(super) fn rr3_plan_match(t: &Rr3Target, m: &Rr3Manifest, mode: &str) -> Result<(), Rr3Err> {
    if m.target != t.id {
        return Err(rr3_err(
            RR3_TARGET,
            format!("清单目标 {} 与 --target {} 不一致", m.target, t.id),
            "使用与目标匹配的清单，禁止错板烧录",
        ));
    }
    if !t.modes.iter().any(|x| x == mode) {
        return Err(rr3_err(
            RR3_TARGET,
            format!(
                "目标 {} 不支持模式 {mode}（支持: {}）",
                t.id,
                t.modes.join(",")
            ),
            "改用目标能力矩阵内的模式",
        ));
    }
    Ok(())
}
