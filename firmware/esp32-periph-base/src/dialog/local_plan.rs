// SPDX-License-Identifier: Apache-2.0
//! 本地语音应答计划（voice-local 纯逻辑）：VAD 唤醒 / 桥文本 → 机制事件序列 +
//! 表情/OLED 文案 + 舵机动作。不触硬件、不依赖 esp-idf，宿主可复放。
//!
//! 阶段语义映射（本地无云）：`AsrDone` = 本地唤醒判决完成；`IntentDone` = 本地
//! 意图/固定应答判决；`TtsDone/PlayDone` = OLED 表情与舵机应答已出；`ActDone` =
//! 动作已入队；`VerifySkipped` = 板侧无回读（与 host 无回读终态契约同口径）。

use rr_dialog_mech::{Rr3ErrorCode, Rr3TurnEvent};
use rr_intent_mech::wake::{rr3_wake_decide, Rr3WakeAction, Rr3WakeCfg};
use rr_intent_mech::{rr3_extract_actions, Rr3IntentAction};

/// 本地固定应答文案（OLED/串口）。
pub(crate) const LOCAL_ACK: &str = "我在";
/// 舵机应答动作：居中 + 点头位（行程内，安全核限位内）。
pub(crate) const LOCAL_CENTER_DEG: u32 = 90;
pub(crate) const LOCAL_NOD_DEG: u32 = 98;

/// 本地输入：VAD 唤醒（无文本）或桥/串口文本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rr3LocalIn<'a> {
    Wake,
    Text(&'a str),
}

/// 本地应答计划（纯数据；`events` 不含 `rr3_open` 已发的 Wake/Segment*）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rr3LocalPlan {
    pub events: Vec<Rr3TurnEvent>,
    pub fail: Option<Rr3ErrorCode>,
    pub face: &'static str,
    pub oled: &'static str,
    pub moves: Vec<(Option<u32>, Option<u32>)>,
    pub acted: usize,
}

const RR3_LOCAL_EVENTS: [Rr3TurnEvent; 6] = [
    Rr3TurnEvent::AsrDone,
    Rr3TurnEvent::IntentDone,
    Rr3TurnEvent::TtsDone,
    Rr3TurnEvent::PlayDone,
    Rr3TurnEvent::ActDone,
    Rr3TurnEvent::VerifySkipped,
];

fn rr3_nod() -> Vec<(Option<u32>, Option<u32>)> {
    vec![(Some(LOCAL_CENTER_DEG), Some(LOCAL_NOD_DEG))]
}

fn rr3_ack_plan() -> Rr3LocalPlan {
    Rr3LocalPlan {
        events: RR3_LOCAL_EVENTS.to_vec(),
        fail: None,
        face: "talk",
        oled: LOCAL_ACK,
        moves: rr3_nod(),
        acted: 1,
    }
}

fn rr3_silent_plan() -> Rr3LocalPlan {
    Rr3LocalPlan {
        events: Vec::new(),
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
            moves.push((Some(angle_deg.clamp(0, 180) as u32), None));
        }
    }
    if moves.is_empty() {
        return rr3_ack_plan();
    }
    Rr3LocalPlan {
        events: RR3_LOCAL_EVENTS.to_vec(),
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
