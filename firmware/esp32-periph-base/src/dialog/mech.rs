// SPDX-License-Identifier: Apache-2.0
//! ESP 对话机制控制面（N-19）：结构化错误码映射、阶段 tick 闸门、事件结果消费、
//! 轮末机制记录输出（字段口径与 host `rr3_json` 一致）。
//!
//! 语义与 host 同源：`Retry` 不转终态（N-21）；`on_event` 拒绝即中止本轮并计
//! `mech_fail`；失败路径统一 `on_fail` 落 Failed；超 deadline/阶段预算落
//! Cancelled/Failed 并计 `mech_timeout`。

pub(super) use rr_cloud_proto::rr3_mech_code;
use rr_dialog_mech::{
    Rr3CancelReason, Rr3ErrorCode, Rr3Turn, Rr3TurnEvent, Rr3TurnRecord, Rr3TurnState, Rr3TurnTick,
};

/// 对话轮机制门面：注入时钟驱动 `rr-dialog-mech`，记录失败/超时计数。
pub(super) struct Rr3EspMech {
    turn: Rr3Turn,
    aborted: bool,
    fail: u32,
    timeout: u32,
}

impl Rr3EspMech {
    /// 开场：Wake → SegmentStart → SegmentDone（同 host 开场序列）。
    pub(super) fn rr3_open(now: u64) -> Self {
        let mut m = Self {
            turn: Rr3Turn::new(now),
            aborted: false,
            fail: 0,
            timeout: 0,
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
                    println!("[dialog] 机制事件 {} 落终态 {}", ev.name(), state.name());
                    return false;
                }
                true
            }
            Err(e) => {
                self.aborted = true;
                self.fail = self.fail.saturating_add(1);
                println!("[dialog] 机制迁移拒绝 {}（{e:?}）", ev.name());
                false
            }
        }
    }

    /// 阶段闸门：`Retry` 放行（N-21 同口径），deadline/重试耗尽才中止。
    pub(super) fn rr3_gate(&mut self, now: u64) -> bool {
        if self.aborted {
            return false;
        }
        match self.turn.tick(now) {
            Rr3TurnTick::Idle | Rr3TurnTick::Retry => true,
            Rr3TurnTick::Cancelled(r) => {
                self.aborted = true;
                self.timeout = self.timeout.saturating_add(1);
                println!("[dialog] 机制取消（{}）", r.name());
                false
            }
            Rr3TurnTick::Failed(code) => {
                self.aborted = true;
                self.timeout = self.timeout.saturating_add(1);
                println!("[dialog] 机制阶段超时（{}）", code.name());
                false
            }
        }
    }

    /// 失败落位：走 `on_fail`（可重试阶段延长预算，否则 Failed 终态）。
    pub(super) fn rr3_fail(&mut self, code: Rr3ErrorCode, now: u64) {
        if self.aborted {
            return;
        }
        match self.turn.on_fail(code, now) {
            Ok(state) if matches!(state, Rr3TurnState::Cancelled | Rr3TurnState::Failed) => {
                self.aborted = true;
            }
            Ok(_) => {}
            Err(_) => self.aborted = true,
        }
    }

    pub(super) fn rr3_cancel(&mut self, reason: Rr3CancelReason, now: u64) {
        if !self.aborted {
            self.aborted = true;
            let _ = self.turn.cancel_with(reason, now);
        }
    }

    pub(super) fn rr3_aborted(&self) -> bool {
        self.aborted
    }

    pub(super) fn rr3_fail_count(&self) -> u32 {
        self.fail
    }

    pub(super) fn rr3_timeout_count(&self) -> u32 {
        self.timeout
    }

    pub(super) fn rr3_record(&self, now: u64) -> Rr3TurnRecord {
        self.turn.record(now)
    }

    /// 机制记录（字段名与 host `rr3_json` 完全一致，手写序列化避免额外分配）。
    pub(super) fn rr3_json(&self, now: u64) -> String {
        let r = self.rr3_record(now);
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

    pub(super) fn rr3_line(&self, now: u64) -> String {
        let r = self.rr3_record(now);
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
}

fn rr3_opt(v: Option<&'static str>) -> String {
    v.map_or_else(|| "null".to_string(), |s| format!("\"{s}\""))
}
