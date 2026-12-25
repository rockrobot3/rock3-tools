// SPDX-License-Identifier: Apache-2.0
//! 对话轮播报段（自 `dialog.rs` 拆出）：云 TTS 流式 PCM → 16 KB 播放环 →
//! 有界等待播完 → 表情回 idle；TtsDone/PlayDone 事件按真实时点回传机制核。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rr_dialog_mech::{Rr3Turn, Rr3TurnEvent};

use super::{rr3_beat_dialog, rr3_face, rr3_mech_ev};
use crate::state::{lock_bus, now_ms, Bus};

/// 播放等待轮询步长与余量。
const PLAY_POLL_MS: u64 = 200;
const PLAY_SLACK_MS: u64 = 3_000;

/// TTS 段：回复文本 → 云 PCM 4 KB 流式 → 16 KB 播放环 → 有界等待播完 → 表情 idle。
pub(super) fn rr3_speak_stage(
    bus: &Arc<Mutex<Bus>>,
    reply: &str,
    mut mech: Option<&mut Rr3Turn>,
) -> String {
    if reply.trim().is_empty() {
        rr3_face(bus, "idle");
        return "tts=skip(空回复)".to_string();
    }
    crate::mem::rr3_heap_mark("tts", "stream-start");
    if let Err(e) = crate::playout::rr3_play_wait_idle() {
        rr3_face(bus, "idle");
        return format!("tts_fail={e}");
    }
    let (played0, fail0) = {
        let b = lock_bus(bus);
        (b.st.tts_played, b.st.tts_fail)
    };
    rr3_face(bus, "talk");
    let (pcm, want_ms) = match crate::cloud::rr3_tts_stream(reply, Some(rr3_beat_dialog)) {
        Ok(v) => v,
        Err(e) => {
            rr3_face(bus, "idle");
            return format!("tts_fail={e}");
        }
    };
    crate::mem::rr3_heap_mark("tts", "stream-ok");
    if let Some(m) = mech.as_deref_mut() {
        rr3_mech_ev(m, Rr3TurnEvent::TtsDone, now_ms());
    }
    rr3_wait_played(bus, played0, fail0, want_ms + PLAY_SLACK_MS);
    if let Some(m) = mech.as_deref_mut() {
        rr3_mech_ev(m, Rr3TurnEvent::PlayDone, now_ms());
    }
    let failed = {
        let b = lock_bus(bus);
        b.st.tts_fail > fail0
    };
    rr3_face(bus, "idle");
    if failed {
        format!("tts_fail=播放中止 pcm={pcm}B")
    } else {
        format!("tts_ms={want_ms} pcm={pcm}B")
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
