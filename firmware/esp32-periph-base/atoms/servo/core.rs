// SPDX-License-Identifier: Apache-2.0
//! servo 原子件 · 机制核（共享核心：行程真值/换算/拒收判据；esp32 与 pi 同件复用）。
//!
//! **格位对齐申报**：本件服务 `act.servo` 格位（esp32-mini 装配单格主 = rr3-act 宿主件，
//! 板侧经桥执行）；板侧执行面**不冒领格主**、不立 atom.toml——`provides` 恰一格是格主面法则。
//!
//! **机制与策略分离**：本文件零策略字面量——行程/中位读生成表（真值点
//! rock3-hardware/machines/axis/{esp32-mini,esp32s3-mini}-*.toml 按目标 cfg 取本机档案），duty 锚点（`DUTY_MIN`/`DUTY_MAX`）由调用方
//! （[`crate::board`] 策略面）**按参传入**；换板/换舵机只动 board.rs，本文件零板名。
//! 行程生成物自本件引入（include! 路径相对本文件）；策略面经 `use
//! crate::servo::RR3_AXIS_*` 取中位锚——策略→机制单向依赖。
//!
//! 轴行程**点名拒收**（fail-closed：静默钳到边界会让调用方误以为按给值生效），
//! 三处调用方共用同一判据同一文案，杜绝控制/运行口径漂移。

// 板侧行程常量表生成物（RR3_AXIS_<INSTANCE> 三元组 + rr3_axis_travel 查表）——
// 真值点 rock3-hardware/machines/axis/{esp32-mini,esp32s3-mini}-*.toml（按 esp32s3 feature 分支取本机）、生成器 rock3-tools/cli/rr3-codegen（批N3 件五
// 门 g 收敛：行程唯一真值点在档案，任何文件不得手写行程字面量；WANDER/SCAN/
// 越程拒收的判据全部读生成表）。include! 路径相对本文件（atoms/servo/）。
include!("../../src/axis_gen.rs");

// 换算与行程判定的机制体在 periph-mech（P0-A A3）：本件只持本板生成表（策略面 →
// 机制单向依赖），判据/文案/公式零副本。
use periph_mech::periph_core::{rr3_axis_check, rr3_deg_to_duty};

/// 轴身份（行程/中位/点名都从生成表查得——机制不写字面量；查无此轴 panic =
/// 生成物与本枚举失配，fail-closed 不静默）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Pan,
    Tilt,
}

impl Axis {
    /// 轴名（点名文案用，与帧面 `axis` 键取值同串）。
    pub(crate) fn name(self) -> &'static str {
        match self {
            Axis::Pan => "pan",
            Axis::Tilt => "tilt",
        }
    }

    /// 本轴绝对行程区间 `[lo, hi]`（WANDER 端点与 SCAN 判据点都从这里取，
    /// 机制不另写字面量）——生成表 [`rr3_axis_travel`] 查得；查无此轴 panic
    /// （Axis 枚举与生成表同源，此处失配 = 生成物缺失，fail-closed 不静默）。
    pub(crate) fn range(self) -> (u32, u32) {
        match rr3_axis_travel(self.name()) {
            Some((lo, hi, _)) => (lo, hi),
            None => panic!(
                "轴 {} 无行程表（axis_gen.rs 生成物与 Axis 枚举失配）",
                self.name()
            ),
        }
    }

    /// 本轴中位锚（boot 置位与角度行基准）——生成表查得，同上 fail-closed。
    pub(crate) fn center_deg(self) -> u32 {
        match rr3_axis_travel(self.name()) {
            Some((_, _, center)) => center,
            None => panic!(
                "轴 {} 无行程表（axis_gen.rs 生成物与 Axis 枚举失配）",
                self.name()
            ),
        }
    }
}

/// 角度 → duty ticks（线性 0–180 ↦ duty_min–duty_max；入参已由调用方 clamp
/// 0–180）。duty 锚点由调用方按参传入（策略量，见模块文档）。
pub(crate) fn deg_to_duty(deg: u32, duty_min: u32, duty_max: u32) -> u32 {
    rr3_deg_to_duty(deg, duty_min, duty_max)
}

/// 轴行程校验（**纯函数**：只算不碰硬件，控制面能在下发作业前即时拒）。
/// 与运行面 [`crate::periph::RtPeriph::servo_set`] 共用同一判据、同一文案。
pub(crate) fn axis_check(axis: Axis, deg: u32) -> Result<u32, String> {
    let Some((lo, hi, center)) = rr3_axis_travel(axis.name()) else {
        return Err(format!(
            "{} 轴无行程表（axis_gen.rs 生成物缺轴）",
            axis.name()
        ));
    };
    rr3_axis_check(axis.name(), lo, hi, center, deg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_rej_out_named() {
        // 协议级越界（>180）先行拒
        assert_eq!(
            axis_check(Axis::Pan, 200).unwrap_err(),
            "角度超范围 0-180: 200"
        );
        // 行程越界点名拒收（fail-closed，不静默钳位）——文案与调用方断言同源
        assert_eq!(
            axis_check(Axis::Pan, 83).unwrap_err(),
            "pan 轴超出行程 [84, 144]（中位 114°）: 83"
        );
        assert_eq!(
            axis_check(Axis::Tilt, 89).unwrap_err(),
            "tilt 轴超出行程 [90, 140]（中位 115°）: 89"
        );
        assert_eq!(axis_check(Axis::Pan, 84).unwrap(), 84);
        assert_eq!(axis_check(Axis::Tilt, 90).unwrap(), 90);
    }
}
