// SPDX-License-Identifier: Apache-2.0
//! 本地语音闭环执行面（voice-local）：VAD 唤醒 → OLED 表情 + 舵机应答，
//! 以及桥/串口文本意图；全程离线（无云、无 TLS）。云认知经桥交宿主。
//! 机制记录与云端轮同形（`[dialog] 本地 ... | 机制行 | JSON`），失败可定位。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::local_plan::{rr3_local_plan, Rr3LocalIn, Rr3LocalPlan};
use super::mech::Rr3EspMech;
use super::{rr3_face, S3_WAKE_CFG};
use crate::board::BOOT_TILT_DEG;
use crate::state::{lock_bus, now_ms, push_job, Bus, Job};

/// 最近一次本地唤醒命中时刻（ms；xtensa 无 64 位原子，用 Mutex）。
static LAST_WAKE_MS: Mutex<Option<u64>> = Mutex::new(None);
/// 本地应答是否处于激活态（offset 时回落 idle/俯仰）。
static LOCAL_ACTIVE: AtomicBool = AtomicBool::new(false);

/// VAD 起音唤醒：固定本地应答（OLED 表情 + 舵机点头），离线闭环。
pub(crate) fn rr3_local_wake(bus: &Arc<Mutex<Bus>>) {
    rr3_local_run(bus, Rr3LocalIn::Wake);
}

/// VAD 收音结束：应答态回落 idle 与中位俯仰（仅当本地应答激活）。
pub(crate) fn rr3_local_end(bus: &Arc<Mutex<Bus>>) {
    if !LOCAL_ACTIVE.swap(false, Ordering::AcqRel) {
        return;
    }
    rr3_face(bus, "idle");
    push_job(
        bus,
        Job::Move {
            pan: None,
            tilt: Some(BOOT_TILT_DEG),
        },
    );
}

/// 桥/串口文本：本地唤醒门 → 意图（舵机）或固定应答。
pub(crate) fn rr3_local_text(bus: &Arc<Mutex<Bus>>, text: &str) {
    rr3_local_run(bus, Rr3LocalIn::Text(text));
}

fn rr3_local_run(bus: &Arc<Mutex<Bus>>, inp: Rr3LocalIn<'_>) {
    let now = now_ms();
    let last = *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner());
    let plan = rr3_local_plan(inp, &S3_WAKE_CFG, now, last);
    let mut mech = Rr3EspMech::rr3_open(now);
    let done = rr3_local_mech(&mut mech, &plan);
    if done {
        rr3_local_apply(bus, &plan);
    } else {
        rr3_face(bus, "idle");
    }
    if plan.fail.is_none() && done {
        *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner()) = Some(now);
        LOCAL_ACTIVE.store(true, Ordering::Release);
    }
    let t = now_ms();
    println!(
        "[dialog] 本地闭环 face={} oled='{}' acted={} {} | {}",
        plan.face,
        plan.oled,
        plan.acted,
        mech.rr3_line(t),
        mech.rr3_json(t)
    );
}

/// 机制推进：闸门 + 事件逐个消费；失败落 `on_fail`；任一拒绝即中止（零补发）。
fn rr3_local_mech(mech: &mut Rr3EspMech, plan: &Rr3LocalPlan) -> bool {
    if let Some(code) = plan.fail {
        mech.rr3_fail(code, now_ms());
        return false;
    }
    for ev in &plan.events {
        let now = now_ms();
        if !(mech.rr3_gate(now) && mech.rr3_ev(*ev, now)) {
            println!("[dialog] 本地机制中止 ev={}（不再补发后续事件）", ev.name());
            return false;
        }
    }
    true
}

/// 动作落地：表情（OLED）+ 舵机作业入队（停掉自主漫游，应答优先）。
fn rr3_local_apply(bus: &Arc<Mutex<Bus>>, plan: &Rr3LocalPlan) {
    rr3_face(bus, plan.face);
    if plan.moves.is_empty() {
        return;
    }
    {
        let mut b = lock_bus(bus);
        b.st.wander_on = false;
    }
    for (pan, tilt) in &plan.moves {
        push_job(
            bus,
            Job::Move {
                pan: *pan,
                tilt: *tilt,
            },
        );
    }
}
