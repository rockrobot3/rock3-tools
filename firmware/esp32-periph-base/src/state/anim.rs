// SPDX-License-Identifier: Apache-2.0
//! 表情微动作（批907 自 `state.rs` 拆出）：眨眼/扫视决策与扫摆步进，纯计算
//! 不碰硬件（运行面决策段持锁调用）。状态字段与时钟/随机源在父册，本册只
//! 编排 `PeriphState` 的微动作方法。

use super::{esp_random_u32, now_ms, PeriphState};
use crate::face::EyeStyle;
use crate::servo::{wander_step, Axis};

struct Rr3Life {
    names: &'static [&'static str],
    open: Option<(u64, u32, u32)>,
    height: Option<(u64, u32, u32)>,
    dx: Option<(u64, &'static [i16])>,
    dy: Option<(u64, &'static [i16])>,
}

const RR3_LIFE_TABLE: &[Rr3Life] = &[
    Rr3Life {
        names: &["idle"],
        open: None,
        height: Some((900, 100, 4)),
        dx: None,
        dy: None,
    },
    Rr3Life {
        names: &["talk"],
        open: Some((180, 55, 15)),
        height: None,
        dx: None,
        dy: None,
    },
    Rr3Life {
        names: &["happy"],
        open: None,
        height: None,
        dx: None,
        dy: Some((220, &[0, 1, 0, -1])),
    },
    Rr3Life {
        names: &["love"],
        open: None,
        height: Some((300, 100, 12)),
        dx: Some((450, &[-2, 2])),
        dy: None,
    },
    Rr3Life {
        names: &["dizzy"],
        open: None,
        height: None,
        dx: Some((160, &[6, 4, 0, -4, -6, -4, 0, 4])),
        dy: Some((160, &[0, -2, -3, -2, 0, 2, 3, 2])),
    },
    Rr3Life {
        names: &["surprised"],
        open: None,
        height: None,
        dx: None,
        dy: Some((300, &[-3, -1])),
    },
    Rr3Life {
        names: &["sleepy"],
        open: Some((1100, 18, 8)),
        height: None,
        dx: None,
        dy: None,
    },
    Rr3Life {
        names: &["think"],
        open: None,
        height: None,
        dx: Some((850, &[0, 3])),
        dy: None,
    },
    Rr3Life {
        names: &["listen"],
        open: None,
        height: None,
        dx: Some((900, &[0, -3])),
        dy: None,
    },
    Rr3Life {
        names: &["turn"],
        open: None,
        height: None,
        dx: Some((900, &[0, 2])),
        dy: None,
    },
    Rr3Life {
        names: &["focus", "angry"],
        open: None,
        height: None,
        dx: None,
        dy: Some((700, &[0, 1])),
    },
];

fn rr3_pulse(now: u64, period: u64, amp: u32) -> u32 {
    if (now / period) % 2 == 0 {
        amp
    } else {
        0
    }
}

impl PeriphState {
    /// 表情自动节拍（纯计算）：临时表情到点回落 idle；idle 静置 3s 自动眨一次
    /// （blink 160ms 后回落 idle；sleepy 仅显式点名可达）。返回下一个要切换的
    /// 表情名与保持时长（由运行面脱锁后调 `rr3_expr_temp`）。
    pub(crate) fn expr_timeout_tick(&mut self) -> Option<(&'static str, u64)> {
        let off = [!self.expr_mode, self.oled_hold].iter().any(|x| *x);
        if off {
            return None;
        }
        let now = now_ms();
        let due = [self.expr_until_ms != 0, now >= self.expr_until_ms]
            .iter()
            .all(|x| *x);
        if due {
            self.expr_until_ms = 0;
            return Some(("idle", 0));
        }
        let idle = [
            self.expr_name == "idle",
            self.last_expr_ms != 0,
            now.saturating_sub(self.last_expr_ms) >= 3_000,
        ]
        .iter()
        .all(|x| *x);
        if idle {
            return Some(("blink", 160));
        }
        None
    }

    /// 表情切换时重置微动作时钟：立即显基态，眨眼/扫视各按随机间隔推迟。
    pub(crate) fn anim_reset(&mut self) {
        let now = now_ms();
        self.blink_until_ms = 0;
        self.glance_until_ms = 0;
        self.next_blink_ms = now + 1800 + (esp_random_u32() % 2400) as u64;
        self.next_glance_ms = now + 2600 + (esp_random_u32() % 3600) as u64;
    }

    /// 表情微动作决策（**纯计算，不碰硬件**——运行面决策段持锁调用）：自动眨眼
    /// （1.8–4.2s 随机间隔，闭 120ms）+ 扫视（2.6–6.2s 间隔，±10px/±3 行四段缓动）
    /// + 表情专属生命动作（说话开合、开心轻跳、爱心脉动、眩晕环绕、惊讶弹跳等）。
    ///
    /// 返回需要重绘的合成参数（None = 与上次一致，省 I2C 不重绘）；非表情模式恒 None。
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
        self.anim_life(now, &mut style);
        if style != self.drawn {
            self.drawn = style;
            Some(style)
        } else {
            None
        }
    }

    /// 眨眼一步：起眨（闭 120ms + 1.8–4.2s 后下次）/ 到点收眨 / 待触发。
    fn anim_blink(&mut self, now: u64) {
        if self.blink_until_ms == 0 {
            if now >= self.next_blink_ms {
                self.blink_until_ms = now + 120;
                self.next_blink_ms = now + 1800 + (esp_random_u32() % 2400) as u64;
            }
        } else if now >= self.blink_until_ms {
            self.blink_until_ms = 0;
        }
    }

    /// 扫视一步：640ms 四段缓动（0→半程→目标→半程→0），叠加到 style。
    fn anim_glance(&mut self, now: u64, style: &mut EyeStyle) {
        if self.glance_until_ms == 0 {
            if now >= self.next_glance_ms {
                self.glance_start(now);
            }
            return;
        }
        if now >= self.glance_until_ms {
            self.glance_until_ms = 0;
            return;
        }
        let elapsed = 640u64.saturating_sub(self.glance_until_ms.saturating_sub(now));
        let k = (elapsed >= 80) as i16 + (elapsed >= 240) as i16
            - (elapsed >= 460) as i16
            - (elapsed >= 580) as i16;
        style.dx += self.glance_dx * k / 2;
        style.dy += self.glance_dy * k / 2;
    }

    /// 起扫：随机目标偏移（±10px/±3 行）与固定 640ms 缓动窗，下次 2.6–6.2s。
    fn glance_start(&mut self, now: u64) {
        self.glance_dx = (esp_random_u32() % 21) as i16 - 10;
        self.glance_dy = (esp_random_u32() % 7) as i16 - 3;
        self.glance_until_ms = now + 640;
        self.next_glance_ms = now + 2600 + (esp_random_u32() % 3600) as u64;
    }

    /// 表情专属生命动作：按 100ms 级节拍量化，同拍不重绘，避免 I2C 刷屏。
    fn anim_life(&self, now: u64, style: &mut EyeStyle) {
        let name = self.expr_name.as_str();
        let Some(life) = RR3_LIFE_TABLE.iter().find(|l| l.names.contains(&name)) else {
            return;
        };
        if let Some((p, base, amp)) = life.open {
            style.open = base + rr3_pulse(now, p, amp);
        }
        if let Some((p, base, amp)) = life.height {
            style.height_pct = base + rr3_pulse(now, p, amp);
        }
        if let Some((p, arr)) = life.dx {
            style.dx += arr[(now / p) as usize % arr.len()];
        }
        if let Some((p, arr)) = life.dy {
            style.dy += arr[(now / p) as usize % arr.len()];
        }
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
