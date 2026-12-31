// SPDX-License-Identifier: Apache-2.0
//! 本地语音应答计划（voice-local 纯逻辑）：VAD 唤醒 / 桥文本 → 表情/OLED 文案 +
//! 舵机动作 + 失败码；机制记录由 `rr-dialog-mech::rr3_local_ack` 统一产出（应用层
//! 不手写轮次事件序列，R2-e）。

use rr_dialog_mech::Rr3ErrorCode;
use rr_intent_mech::wake::{rr3_wake_decide, Rr3WakeAction, Rr3WakeCfg};
use rr_intent_mech::{rr3_extract_actions, Rr3IntentAction};

/// 本地固定应答文案（OLED/串口）。
pub(crate) const LOCAL_ACK: &str = "我在";
/// 舵机应答动作：pan 取档案中位正前方，tilt 以中位为垂直基准做小幅抬头应答
/// （物理 raw 与逻辑 1:1，rlo..rhi = ±25°；8° 足够形成轻点头视觉反馈）。
pub(crate) const LOCAL_CENTER_DEG: u32 = crate::servo::RR3_AXIS_PAN.2;
pub(crate) const LOCAL_REST_DEG: u32 = crate::servo::RR3_AXIS_TILT.2;
pub(crate) const LOCAL_NOD_DEG: u32 = LOCAL_REST_DEG - 8;

/// 本地输入：VAD 唤醒（无文本）或桥/串口文本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rr3LocalIn<'a> {
    Wake,
    Text(&'a str),
}

/// 本地应答计划（纯数据）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rr3LocalPlan {
    pub fail: Option<Rr3ErrorCode>,
    pub face: &'static str,
    pub oled: &'static str,
    pub moves: Vec<(Option<u32>, Option<u32>)>,
    pub acted: usize,
}

fn rr3_nod() -> Vec<(Option<u32>, Option<u32>)> {
    vec![
        (Some(LOCAL_CENTER_DEG), Some(LOCAL_NOD_DEG)),
        (Some(LOCAL_CENTER_DEG), Some(LOCAL_REST_DEG)),
    ]
}

fn rr3_ack_plan() -> Rr3LocalPlan {
    Rr3LocalPlan {
        fail: None,
        face: "talk",
        oled: LOCAL_ACK,
        moves: rr3_nod(),
        acted: 1,
    }
}

fn rr3_silent_plan() -> Rr3LocalPlan {
    Rr3LocalPlan {
        fail: Some(Rr3ErrorCode::NoSpeech),
        face: "idle",
        oled: "静默",
        moves: Vec::new(),
        acted: 0,
    }
}

/// 文本意图：舵机动作逐个落计划；无舵机动作（含继电器词/闲聊）回固定点头应答。
fn rr3_text_plan(text: &str) -> Rr3LocalPlan {
    let mut moves = Vec::new();
    for a in rr3_extract_actions(text) {
        if let Rr3IntentAction::Servo { angle_deg } = a {
            if let Ok(deg) = i32::try_from(angle_deg) {
                if let Ok(raw) = crate::board::ui_to_raw(crate::servo::Axis::Pan, deg) {
                    moves.push((Some(raw), None));
                }
            }
        }
    }
    if moves.is_empty() {
        return rr3_ack_plan();
    }
    Rr3LocalPlan {
        fail: None,
        face: "happy",
        oled: "执行",
        acted: moves.len(),
        moves,
    }
}

/// 纯计划入口：VAD 唤醒固定应答；文本走唤醒门（忽略静默/命中应答/后续意图）。
pub(crate) fn rr3_local_plan(
    inp: Rr3LocalIn<'_>,
    cfg: &Rr3WakeCfg,
    now: u64,
    last_wake: Option<u64>,
) -> Rr3LocalPlan {
    let Rr3LocalIn::Text(text) = inp else {
        return rr3_ack_plan();
    };
    match rr3_wake_decide(text, cfg, now, last_wake) {
        Rr3WakeAction::Ignore => rr3_silent_plan(),
        Rr3WakeAction::Ack => rr3_ack_plan(),
        Rr3WakeAction::Command(_) | Rr3WakeAction::FollowUp => rr3_text_plan(text),
    }
}
