// SPDX-License-Identifier: Apache-2.0
//! 对话轮播报段（N-19 机制控制面接入；R2-d 三态替换）：云 TTS 流式 PCM →
//! 16 KB 播放环 → 有界等待三态（`Played | Stopped | Timeout`）→ 表情回 idle；
//! 超窗不再冒充成功，由运行器按 `PlaybackFail` 落位。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rr_cloud_proto::Rr3ErrKind;
use rr_dialog_mech::Rr3ErrorCode;
use rr_dialog_runner::Rr3CancelToken;

use super::{rr3_beat_dialog, rr3_face, rr3_face_temp};
use crate::log::{rr3_info, rr3_warn};
use crate::state::{lock_bus, now_ms, Bus};

/// 播放等待轮询步长（20–50ms：cancel/预算检查窗口）与余量。
const PLAY_POLL_MS: u64 = 50;
const PLAY_SLACK_MS: u64 = 3_000;
/// 取消/显式停播后 `tts_fail` 收敛上界（ms；R1-d 50ms 内落袋）。
pub(super) const RR3_STOP_CONVERGE_MS: u64 = 50;

/// 本地停播标志读取（宿主 stop 置位）。
pub(super) fn rr3_stop_flag(bus: &Arc<Mutex<Bus>>) -> bool {
    lock_bus(bus).st.tts_stop
}

/// 轮首/轮末清本地停播标志。
pub(super) fn rr3_stop_clear(bus: &Arc<Mutex<Bus>>) {
    lock_bus(bus).st.tts_stop = false;
}

/// 显式停播（宿主 stop/面板停止）：置标志 + 立即中止播放环（清 16KB 环）。
pub(crate) fn rr3_dialog_stop(bus: &Arc<Mutex<Bus>>) {
    lock_bus(bus).st.tts_stop = true;
    crate::playout::rr3_play_abort();
    rr3_face(bus, "idle");
    rr3_info("dialog", "显式停播：置取消标志并中止播放环");
}

/// 取消/停播判定（运行器令牌或本地标志任一成立）。
pub(super) fn rr3_cancelled(bus: &Arc<Mutex<Bus>>, cancel: &Rr3CancelToken) -> bool {
    cancel.poll(now_ms()).is_some() || rr3_stop_flag(bus)
}

/// 等 `tts_fail` 落袋（有界 50ms）：取消后计数收敛，不把已播/已停串账。
pub(super) fn rr3_wait_fail(bus: &Arc<Mutex<Bus>>, base: (u64, u32)) -> bool {
    let v = rr3_wait_until(
        RR3_STOP_CONVERGE_MS,
        now_ms,
        || {
            let b = lock_bus(bus);
            (b.st.stats.tts_fail > base.1).then_some(Rr3Wait::Played)
        },
        || false,
        || thread::sleep(Duration::from_millis(5)),
    );
    v == Rr3Wait::Played
}

/// 播放等待三态（R1-d/R2-d）：超窗不得走成功路径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rr3Wait {
    Played,
    Stopped,
    Timeout,
}

/// TTS 起流与收流：等待播放面空闲 → 结构化失败 → `(PCM 字节, 应播毫秒)`。
pub(super) fn rr3_tts_open(
    bus: &Arc<Mutex<Bus>>,
    reply: &str,
    budget_ms: u32,
) -> Result<(usize, u64), crate::cloud::Rr3TtsErr> {
    crate::mem::rr3_heap_mark("tts", "stream-start");
    crate::playout::rr3_play_wait_idle()
        .map_err(|e| crate::cloud::Rr3TtsErr::Playback(format!("播报前播放面未空闲: {e}")))?;
    rr3_face(bus, "talk");
    crate::cloud::rr3_tts_stream_kind(reply, Some(rr3_beat_dialog), budget_ms)
}

/// 播放计数基线（起播前抓取；之后按增量判三态）。
pub(super) fn rr3_play_base(bus: &Arc<Mutex<Bus>>) -> (u64, u32) {
    let b = lock_bus(bus);
    (b.st.stats.tts_played, b.st.stats.tts_fail)
}

/// 按应播时长 + 余量求等待窗，执行三态等待（端口与降级播报共用）。
pub(super) fn rr3_wait_play(
    bus: &Arc<Mutex<Bus>>,
    base: (u64, u32),
    want_ms: u64,
    cancel: &Rr3CancelToken,
) -> Rr3Wait {
    rr3_wait_played(bus, base, want_ms.saturating_add(PLAY_SLACK_MS), cancel)
}

/// 播放等待：按 `tts_played/tts_fail` 增量收敛，轮询期查 cancel 并续心跳。
pub(super) fn rr3_wait_played(
    bus: &Arc<Mutex<Bus>>,
    base: (u64, u32),
    max_ms: u64,
    cancel: &Rr3CancelToken,
) -> Rr3Wait {
    let verdict = rr3_wait_until(
        max_ms,
        now_ms,
        || {
            let b = lock_bus(bus);
            rr3_wait_verdict(b.st.stats.tts_played, b.st.stats.tts_fail, base)
        },
        || rr3_cancelled(bus, cancel),
        || {
            rr3_beat_dialog();
            thread::sleep(Duration::from_millis(PLAY_POLL_MS));
        },
    );
    if verdict == Rr3Wait::Stopped && rr3_cancelled(bus, cancel) {
        crate::playout::rr3_play_abort();
        if !rr3_wait_fail(bus, base) {
            rr3_info("dialog", &format!("取消后 tts_fail 未在 {RR3_STOP_CONVERGE_MS}ms 内收敛（播放线程未在块边界响应）"));
        }
    }
    if verdict == Rr3Wait::Timeout {
        rr3_info(
            "dialog",
            &format!("播放等待超窗 {max_ms}ms（tts_played 未推进）"),
        );
    }
    verdict
}

/// 三态判定：失败增量优先（中止不冒充播完），其次播放增量，否则继续等。
pub(super) fn rr3_wait_verdict(played: u64, fail: u32, base: (u64, u32)) -> Option<Rr3Wait> {
    if fail > base.1 {
        return Some(Rr3Wait::Stopped);
    }
    if played > base.0 {
        return Some(Rr3Wait::Played);
    }
    None
}

/// 有界等待骨架（注入时钟/探针/取消/休眠；纯逻辑可单测超窗负例）。
pub(super) fn rr3_wait_until<F, P, C, S>(
    max_ms: u64,
    mut now: F,
    mut probe: P,
    mut cancelled: C,
    mut pause: S,
) -> Rr3Wait
where
    F: FnMut() -> u64,
    P: FnMut() -> Option<Rr3Wait>,
    C: FnMut() -> bool,
    S: FnMut(),
{
    let t0 = now();
    loop {
        if cancelled() {
            return Rr3Wait::Stopped;
        }
        if let Some(w) = probe() {
            return w;
        }
        if now().saturating_sub(t0) >= max_ms {
            return Rr3Wait::Timeout;
        }
        pause();
    }
}

/// 无机制面播报（降级播报）：单次尝试 + 三态等待，失败按错误码回报。
pub(super) fn rr3_speak_plain(bus: &Arc<Mutex<Bus>>, reply: &str) -> Result<String, Rr3ErrorCode> {
    if reply.trim().is_empty() {
        rr3_face(bus, "idle");
        return Err(Rr3ErrorCode::NoSpeech);
    }
    let base = rr3_play_base(bus);
    let budget = rr_cloud_proto::RR3_CONTRACT_HTTP_TIMEOUT_MS as u32;
    let (pcm, want_ms) = match rr3_tts_open(bus, reply, budget) {
        Ok(v) => v,
        Err(e) => {
            rr3_face(bus, "idle");
            rr3_warn("dialog", &format!("降级 TTS 失败: {e}"));
            return Err(rr3_tts_code(&e));
        }
    };
    crate::mem::rr3_heap_mark("tts", "stream-ok");
    let max_ms = want_ms.saturating_add(PLAY_SLACK_MS);
    let cancel = Rr3CancelToken::new(now_ms(), max_ms.min(u64::from(u32::MAX)) as u32);
    match rr3_wait_played(bus, base, max_ms, &cancel) {
        Rr3Wait::Played => {
            rr3_face_temp(bus, "happy", 1800);
            Ok(format!("tts_ms={want_ms} pcm={pcm}B"))
        }
        Rr3Wait::Stopped => {
            rr3_face_temp(bus, "surprised", 1500);
            Err(Rr3ErrorCode::PlaybackFail)
        }
        Rr3Wait::Timeout => {
            rr3_face_temp(bus, "sad", 2500);
            Err(Rr3ErrorCode::PlaybackFail)
        }
    }
}

fn rr3_tts_code(e: &crate::cloud::Rr3TtsErr) -> Rr3ErrorCode {
    match e {
        crate::cloud::Rr3TtsErr::Cloud(kind, _) => rr_cloud_proto::rr3_mech_code("tts", *kind),
        crate::cloud::Rr3TtsErr::Playback(_) => Rr3ErrorCode::PlaybackFail,
        crate::cloud::Rr3TtsErr::Config(_) => {
            rr_cloud_proto::rr3_mech_code("tts", Rr3ErrKind::Unknown)
        }
    }
}
