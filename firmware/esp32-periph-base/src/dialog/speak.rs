// SPDX-License-Identifier: Apache-2.0
//! 对话轮播报段（N-19 机制控制面接入）：云 TTS 流式 PCM → 16 KB 播放环 →
//! 有界等待播完 → 表情回 idle；阶段闸门/事件结果全部消费，失败回结构化错误码
//! 交对话轮 `on_fail` 落位（不再无条件补发 TtsDone/PlayDone）。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rr_cloud_proto::Rr3ErrKind;
use rr_dialog_mech::{Rr3ErrorCode, Rr3TurnEvent};

use super::mech::{rr3_mech_code, Rr3EspMech};
use super::{rr3_beat_dialog, rr3_face};
use crate::state::{lock_bus, now_ms, Bus};

/// 播放等待轮询步长与余量。
const PLAY_POLL_MS: u64 = 200;
const PLAY_SLACK_MS: u64 = 3_000;

/// 播报段失败：`Code` 交机制核 `on_fail`；`Aborted` 表示机制核已中止（预算尽/拒迁）。
pub(super) enum Rr3SpeakFail {
    Code(Rr3ErrorCode),
    Aborted,
}

/// TTS 段：回复文本 → 云 PCM 4 KB 流式 → 16 KB 播放环 → 有界等待播完 → 表情 idle。
pub(super) fn rr3_speak_stage(
    bus: &Arc<Mutex<Bus>>,
    reply: &str,
    mut mech: Option<&mut Rr3EspMech>,
) -> Result<String, Rr3SpeakFail> {
    if reply.trim().is_empty() {
        rr3_face(bus, "idle");
        return Err(Rr3SpeakFail::Code(Rr3ErrorCode::NoSpeech));
    }
    if !rr3_speak_gate(&mut mech) {
        rr3_face(bus, "idle");
        return Err(Rr3SpeakFail::Aborted);
    }
    let (played0, fail0) = {
        let b = lock_bus(bus);
        (b.st.tts_played, b.st.tts_fail)
    };
    let (pcm, want_ms) = rr3_tts_open(bus, reply)?;
    crate::mem::rr3_heap_mark("tts", "stream-ok");
    rr3_speak_ev(&mut mech, Rr3TurnEvent::TtsDone, bus)?;
    rr3_wait_played(bus, played0, fail0, want_ms + PLAY_SLACK_MS);
    rr3_speak_ev(&mut mech, Rr3TurnEvent::PlayDone, bus)?;
    let failed = {
        let b = lock_bus(bus);
        b.st.tts_fail > fail0
    };
    rr3_face(bus, "idle");
    if failed {
        println!("[dialog] 播放中止 pcm={pcm}B");
        return Err(Rr3SpeakFail::Code(Rr3ErrorCode::PlaybackFail));
    }
    Ok(format!("tts_ms={want_ms} pcm={pcm}B"))
}

fn rr3_speak_gate(mech: &mut Option<&mut Rr3EspMech>) -> bool {
    mech.as_deref_mut().is_none_or(|m| m.rr3_gate(now_ms()))
}

/// TTS 起流与收流：等待播放面空闲 → 结构化失败映射 → 返回 `(PCM 字节, 应播毫秒)`。
fn rr3_tts_open(bus: &Arc<Mutex<Bus>>, reply: &str) -> Result<(usize, u64), Rr3SpeakFail> {
    crate::mem::rr3_heap_mark("tts", "stream-start");
    if let Err(e) = crate::playout::rr3_play_wait_idle() {
        rr3_face(bus, "idle");
        println!("[dialog] 播报前播放面未空闲: {e}");
        return Err(Rr3SpeakFail::Code(Rr3ErrorCode::PlaybackFail));
    }
    rr3_face(bus, "talk");
    match crate::cloud::rr3_tts_stream_kind(reply, Some(rr3_beat_dialog)) {
        Ok(v) => Ok(v),
        Err(e) => {
            let code = rr3_tts_fail_code(&e);
            rr3_face(bus, "idle");
            println!("[dialog] TTS 流式失败（{}）: {e}", code.name());
            Err(Rr3SpeakFail::Code(code))
        }
    }
}

/// 播报阶段事件推进：先过预算闸门再发事件，任一失败即回 Aborted（机制核已中止）。
fn rr3_speak_ev(
    mech: &mut Option<&mut Rr3EspMech>,
    ev: Rr3TurnEvent,
    bus: &Arc<Mutex<Bus>>,
) -> Result<(), Rr3SpeakFail> {
    let Some(m) = mech.as_deref_mut() else {
        return Ok(());
    };
    if m.rr3_gate(now_ms()) && m.rr3_ev(ev, now_ms()) {
        return Ok(());
    }
    rr3_face(bus, "idle");
    Err(Rr3SpeakFail::Aborted)
}

fn rr3_tts_fail_code(e: &crate::cloud::Rr3TtsErr) -> Rr3ErrorCode {
    match e {
        crate::cloud::Rr3TtsErr::Cloud(kind, _) => rr3_mech_code("tts", *kind),
        crate::cloud::Rr3TtsErr::Playback(_) => Rr3ErrorCode::PlaybackFail,
        crate::cloud::Rr3TtsErr::Config(_) => rr3_mech_code("tts", Rr3ErrKind::Unknown),
    }
}

/// 播放等待：按 `tts_played/tts_fail` 计数收敛，轮询期续 dialog 心跳。
fn rr3_wait_played(bus: &Arc<Mutex<Bus>>, played0: u64, fail0: u32, max_ms: u64) {
    let t0 = now_ms();
    while now_ms().saturating_sub(t0) < max_ms {
        rr3_beat_dialog();
        let (played, fail) = {
            let b = lock_bus(bus);
            (b.st.tts_played, b.st.tts_fail)
        };
        if played > played0 || fail > fail0 {
            return;
        }
        thread::sleep(Duration::from_millis(PLAY_POLL_MS));
    }
    println!("[dialog] 播放等待超窗 {max_ms}ms（tts_played 未推进）");
}
