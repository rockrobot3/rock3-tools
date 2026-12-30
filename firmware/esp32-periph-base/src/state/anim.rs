// SPDX-License-Identifier: Apache-2.0
//! 表情微动作（批907 自 `state.rs` 拆出）：眨眼/扫视决策与扫摆步进，纯计算
//! 不碰硬件（运行面决策段持锁调用）。状态字段与时钟/随机源在父册，本册只
//! 编排 `PeriphState` 的微动作方法。

use super::{esp_random_u32, now_ms, PeriphState};
use crate::face::EyeStyle;
use crate::servo::{wander_step, Axis};

impl PeriphState {
    /// 表情自动节拍（纯计算）：临时表情到点回落 idle；idle 空闲 60s 自动转
    /// sleepy。返回下一个要切换的表情名（由运行面脱锁后调 `rr3_expr_set`）。
    pub(crate) fn expr_timeout_tick(&mut self) -> Option<(&'static str, u64)> {
        if !self.expr_mode || self.oled_hold {
            return None;
        }
        let now = now_ms();
        if self.expr_until_ms != 0 && now >= self.expr_until_ms {
            self.expr_until_ms = 0;
            return Some(("idle", 0));
        }
        if self.expr_name == "idle"
            && self.last_expr_ms != 0
            && now.saturating_sub(self.last_expr_ms) >= 3_000
        {
            return Some(("blink", 450));
        }
        None
    }

    /// 表情切换时重置微动作时钟：立即显基态，眨眼/扫视各按随机间隔推迟。
    pub(crate) fn anim_reset(&mut self) {
        let now = now_ms();
        self.blink_until_ms = 0;
        self.glance_until_ms = 0;
        self.next_blink_ms = now + 2800 + (esp_random_u32() % 2400) as u64;
        self.next_glance_ms = now + 4000 + (esp_random_u32() % 4000) as u64;
    }

    /// 表情微动作决策（**纯计算，不碰硬件**——运行面决策段持锁调用）：自动眨眼
    /// （2.8–5.2s 随机间隔，闭 130ms）+ 随机微扫视（4–8s 间隔，水平 ±6px、垂直
    /// ±2 行，500–900ms 回位）。返回需要重绘的合成参数（None = 与上次一致，
    /// 省 I2C 不重绘）；非表情模式恒 None。渲染由运行面脱锁执行。
    pub(crate) fn anim_decide(&mut self) -> Option<EyeStyle> {
        if !self.expr_mode {
            return None;
        }
        let now = now_ms();
        self.anim_blink(now);
        let mut style = self.base;
        if self.blink_until_ms != 0 {
            style.open = 4;
        }
        self.anim_glance(now, &mut style);
        if style != self.drawn {
            self.drawn = style;
            Some(style)
        } else {
            None
        }
    }

    /// 眨眼一步：起眨（闭 130ms + 2.8–5.2s 后下次）/ 到点收眨 / 待触发。
    fn anim_blink(&mut self, now: u64) {
        if self.blink_until_ms == 0 {
            if now >= self.next_blink_ms {
                self.blink_until_ms = now + 130;
                self.next_blink_ms = now + 2800 + (esp_random_u32() % 2400) as u64;
            }
        } else if now >= self.blink_until_ms {
            self.blink_until_ms = 0;
        }
    }

    /// 微扫视一步：扫视中叠偏移到 style；否则起扫（±6px/±2 行，500–900ms）或收扫。
    fn anim_glance(&mut self, now: u64, style: &mut EyeStyle) {
        if self.glance_until_ms == 0 {
            if now >= self.next_glance_ms {
                self.glance_start(now);
            }
        } else if now >= self.glance_until_ms {
            self.glance_until_ms = 0;
        } else {
            style.dx += self.glance_dx;
            style.dy += self.glance_dy;
        }
    }

    /// 起扫：随机偏移与起止时刻（±6px/±2 行，500–900ms，下次 4–8s）。
    fn glance_start(&mut self, now: u64) {
        self.glance_dx = (esp_random_u32() % 13) as i16 - 6;
        self.glance_dy = match esp_random_u32() % 3 {
            0 => -2,
            1 => 2,
            _ => 0,
        };
        self.glance_until_ms = now + 500 + (esp_random_u32() % 400) as u64;
        self.next_glance_ms = now + 4000 + (esp_random_u32() % 4000) as u64;
    }

    /// 云台自主扫摆决策（**纯计算**，60ms 一拍）：pan 每 2 拍走 2°（≈16.7°/s，
    /// 行程 40° 单程约 2.4s）、tilt 每 4 拍走 3°（≈12.5°/s，行程 10° 单程约 1s），
    /// 端点折返持续不停。**端点 = 本轴行程边界**（[`Axis::range`]，方案 C 分轴限幅：
    /// pan 中位±30° / tilt 中位±10°）——旧版折返点在 0/180，会把舵机推过机械死点
    /// 并持续施力（真板表现为卡死 + 发烫）。步幅下限实测定标：tilt 托整个云台上部
    /// （重载），2°/300ms 部分落死区里视觉近乎不动——tilt 用 3°（≈27 ticks）可见。
    /// **串行降级：同一拍只驱动一轴**（tilt 拍占位时该拍跳过 pan）——两轴错拍，
    /// 削并行峰值电流（适配板载 5V 直供）。返回本拍要点名的单轴动作（None=不动）
    /// + 是否刷角度行（每 20 拍 = 1.2s 一次，省 I2C；模式守卫在刷新处再判）。
    pub(crate) fn wander_decide(&mut self) -> (Option<(Axis, u32)>, bool) {
        if !self.wander_on || now_ms() < self.next_wander_ms {
            return (None, false);
        }
        self.next_wander_ms = now_ms() + 60;
        self.wander_phase = self.wander_phase.wrapping_add(1);
        let mv = if self.wander_phase % 4 == 0 {
            let next = wander_step(
                self.tilt_deg,
                &mut self.wander_tilt_dir,
                3,
                Axis::Tilt.range(),
            );
            self.tilt_deg = next;
            Some((Axis::Tilt, next))
        } else if self.wander_phase % 2 == 0 {
            let next = wander_step(self.pan_deg, &mut self.wander_pan_dir, 2, Axis::Pan.range());
            self.pan_deg = next;
            Some((Axis::Pan, next))
        } else {
            None
        };
        (mv, self.wander_phase % 20 == 0)
    }
}
