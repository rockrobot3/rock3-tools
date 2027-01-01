// SPDX-License-Identifier: Apache-2.0
// 自治壳单测：状态词、SNTP 三态、健康 JSON、心跳位图与判死去抖。

use super::*;

fn health_with(state: Rr3TaskState, timeouts: u32) -> Rr3SupHealth {
    Rr3SupHealth {
        state: [state; RR3_TASK_COUNT],
        timeouts: [timeouts; RR3_TASK_COUNT],
        ticks: 0,
        overruns: 0,
        restarts: 0,
    }
}

#[test]
fn state_cover_variants() {
    assert_eq!(
        rr_autonomy::rr3_state_word(Rr3TaskState::Starting),
        "starting"
    );
    assert_eq!(
        rr_autonomy::rr3_state_word(Rr3TaskState::Running),
        "running"
    );
    assert_eq!(
        rr_autonomy::rr3_state_word(Rr3TaskState::Degraded),
        "degraded"
    );
    assert_eq!(rr_autonomy::rr3_state_word(Rr3TaskState::Dead), "dead");
}

#[test]
fn sntp_three_states() {
    assert_eq!(sntp_word(SNTP_SYNCED), "synced");
    assert_eq!(sntp_word(SNTP_FAILED), "failed");
    assert_eq!(sntp_word(SNTP_UNKNOWN), "unknown");
}

#[test]
fn health_json_off() {
    let j = rr3_health_json();
    assert!(j.contains("\"shell\":\"off\""), "{j}");
    assert!(j.contains("\"capabilities\""), "{j}");
    assert!(!j.contains("tasks"), "无快照不得虚构任务状态");
}

/// 位图口径 = WIRED 任务集（feature 档不同，期望值从同一常量导出，不抄字面）。
fn wired_mask() -> u8 {
    WIRED.iter().fold(0u8, |m, t| m | 1 << t.index())
}

#[test]
fn dead_bits_real_beat() {
    let h = health_with(Rr3TaskState::Dead, 1);
    let all = rr3_dead_bits(&h, &[true; RR3_TASK_COUNT]);
    assert_eq!(all, wired_mask());
    let mut ever = [true; RR3_TASK_COUNT];
    ever[Rr3Task::AudioIn.index()] = false; // 从未起过 → 不触发复位
    let want = wired_mask() & !(1 << Rr3Task::AudioIn.index());
    assert_eq!(rr3_dead_bits(&h, &ever), want);
    let running = health_with(Rr3TaskState::Running, 0);
    assert_eq!(rr3_dead_bits(&running, &ever), 0);
}

#[test]
fn lease_renews_dialog_bit() {
    let dialog = 1 << Rr3Task::Dialog.index();
    assert_eq!(rr3_beat_bits(0, false, dialog), 0, "无租约不补位");
    assert_eq!(
        rr3_beat_bits(0, true, dialog),
        dialog,
        "租约在途补 dialog 位"
    );
    assert_eq!(
        rr3_beat_bits(1 << Rr3Task::Net.index(), true, dialog),
        (1 << Rr3Task::Net.index()) | dialog,
        "原拍位图不丢"
    );
}

#[test]
fn dead_two_cons_ticks() {
    let h = health_with(Rr3TaskState::Dead, 1);
    let ever = [true; RR3_TASK_COUNT];
    let mut gate = Rr3RestartGate::rr3_gate_new(DEAD_TICKS);
    assert!(!gate.rr3_gate_step(rr3_dead_bits(&h, &ever) != 0));
    let alive = health_with(Rr3TaskState::Running, 0);
    assert!(!gate.rr3_gate_step(rr3_dead_bits(&alive, &ever) != 0));
    assert!(
        !gate.rr3_gate_step(rr3_dead_bits(&h, &ever) != 0),
        "清零后重新计数"
    );
}
