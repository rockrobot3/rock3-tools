// SPDX-License-Identifier: Apache-2.0
//! ESP 对话机制控制面（N-19；R2-e 收口）：生产面只投影运行器终态记录
//! （字段口径与 host `rr3_json` 一致）；旧事件推进门面降为测试面，应用代码
//! 不再手写轮次事件序列。

#![cfg_attr(not(feature = "cloud"), allow(dead_code))]
#[cfg(test)]
use crate::log::rr3_info;
#[cfg(feature = "cloud")]
#[cfg(test)]
pub(super) use rr_cloud_proto::rr3_mech_code;
use rr_dialog_mech::{Rr3CancelReason, Rr3ErrorCode, Rr3TurnRecord};
#[cfg(test)]
use rr_dialog_mech::{Rr3Turn, Rr3TurnEvent, Rr3TurnState};

/// 测试面门面：注入时钟驱动 `rr-dialog-mech` 校验迁移/记录（生产路径只走运行器）。
#[cfg(test)]
pub(super) struct Rr3EspMech {
    turn: Rr3Turn,
    aborted: bool,
    #[cfg(test)]
    fail: u32,
}

#[cfg(test)]
impl Rr3EspMech {
    /// 开场：Wake → SegmentStart → SegmentDone（同 host 开场序列）。
    pub(super) fn rr3_open(now: u64) -> Self {
        let mut m = Self {
            turn: Rr3Turn::new(now),
            aborted: false,
            #[cfg(test)]
            fail: 0,
        };
        for ev in [
            Rr3TurnEvent::Wake,
            Rr3TurnEvent::SegmentStart,
            Rr3TurnEvent::SegmentDone,
        ] {
            let _ = m.rr3_ev(ev, now);
        }
        m
    }

    /// 事件推进：拒绝即中止并计 `mech_fail`，调用方必须消费返回值。
    pub(super) fn rr3_ev(&mut self, ev: Rr3TurnEvent, now: u64) -> bool {
        if self.aborted {
            return false;
        }
        match self.turn.on_event(ev, now) {
            Ok(state) => {
                if matches!(state, Rr3TurnState::Cancelled | Rr3TurnState::Failed) {
                    self.aborted = true;
                    rr3_info(
                        "dialog",
                        &format!("机制事件 {} 落终态 {}", ev.name(), state.name()),
                    );
                    return false;
                }
                true
            }
            Err(e) => {
                self.aborted = true;
                #[cfg(test)]
                {
                    self.fail = self.fail.saturating_add(1);
                }
                rr3_info("dialog", &format!("机制迁移拒绝 {}（{e:?}）", ev.name()));
                false
            }
        }
    }

    #[cfg(test)]
    pub(super) fn rr3_aborted(&self) -> bool {
        self.aborted
    }

    #[cfg(test)]
    pub(super) fn rr3_fail_count(&self) -> u32 {
        self.fail
    }

    pub(super) fn rr3_record(&self, now: u64) -> Rr3TurnRecord {
        self.turn.record(now)
    }

    /// 机制记录（字段名与 host `rr3_json` 完全一致）。
    pub(super) fn rr3_json(&self, now: u64) -> String {
        rr3_record_json(&self.rr3_record(now))
    }

    pub(super) fn rr3_line(&self, now: u64) -> String {
        rr3_record_line(&self.rr3_record(now))
    }
}

/// 机制记录 → JSON（字段与 host 同 8 键；运行器终态记录直接投影）。
pub(super) fn rr3_record_json(r: &Rr3TurnRecord) -> String {
    let marks: Vec<String> = r
        .marks
        .iter()
        .map(|m| m.map_or_else(|| "null".to_string(), |v| v.to_string()))
        .collect();
    format!(
        "{{\"state\":\"{}\",\"stage\":\"{}\",\"attempts\":{},\"error\":{},\"cancel\":{},\"elapsed_ms\":{},\"effect_verified\":{},\"marks\":[{}]}}",
        r.state.name(),
        r.stage.name(),
        r.attempts,
        rr3_opt(r.error.map(Rr3ErrorCode::name)),
        rr3_opt(r.cancel.map(Rr3CancelReason::name)),
        r.elapsed_ms,
        r.effect_verified,
        marks.join(",")
    )
}

/// 机制记录 → 单行日志（卡住时定位 state/stage/attempts/error/cancel）。
pub(super) fn rr3_record_line(r: &Rr3TurnRecord) -> String {
    format!(
        "机制: state={} stage={} attempts={} error={} cancel={} elapsed_ms={}",
        r.state.name(),
        r.stage.name(),
        r.attempts,
        r.error.map_or("-", Rr3ErrorCode::name),
        r.cancel.map_or("-", Rr3CancelReason::name),
        r.elapsed_ms
    )
}

fn rr3_opt(v: Option<&'static str>) -> String {
    v.map_or_else(|| "null".to_string(), |s| format!("\"{s}\""))
}
