// SPDX-License-Identifier: Apache-2.0
//! ESP 云端端口适配（R2-d）：把板侧 ASR/LLM/TTS/播放/动作装配成
//! `Rr3TurnPorts`，编排/重试/预算/deadline/终态全交 `rr-dialog-runner` 单轨；
//! 本件只做单次尝试、播报现场与结构化 kind 透传。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rr_cloud_proto::Rr3ErrKind;
use rr_dialog_mech::Rr3TurnRecord;
use rr_dialog_runner::{
    Rr3ActSet, Rr3Action, Rr3CancelToken, Rr3PlayAck, Rr3PortErr, Rr3RunEvent, Rr3StopAck,
    Rr3TurnPorts, Rr3VerifyAck, Rr3VerifyReq,
};
use rr_intent_mech::Rr3IntentAction;

use super::speak::{
    rr3_cancelled, rr3_play_base, rr3_stop_flag, rr3_tts_open, rr3_wait_fail, rr3_wait_play,
    Rr3Wait,
};
use super::stage::rr3_move_pan;
use super::{rr3_beat_dialog, rr3_face};
use crate::log::{rr3_info, rr3_warn};
use crate::state::{lock_bus, now_ms, Bus};

/// 一轮输入来源：内存 PCM 段或 flash spool 记录。
pub(super) enum Rr3EspInput {
    Mem(Vec<i16>),
    Spool(rr_audio_mech::Rr3SegInfo),
}

/// 宿主端口集合：板侧状态按轮隔离；阻塞调用内查运行器取消令牌。
pub(super) struct Rr3EspPorts {
    bus: Arc<Mutex<Bus>>,
    pub(super) input: Rr3EspInput,
    pub(super) user_text: String,
    pub(super) wake_input: Option<String>,
    pub(super) reply_text: String,
    pub(super) ack: bool,
    pub(super) actions: Vec<Rr3IntentAction>,
    pub(super) acted: usize,
    base: (u64, u32),
    want_ms: u64,
    pcm_bytes: usize,
    tts_started: bool,
    stream_fail: bool,
    pub(super) last_err: Option<String>,
}

impl Rr3EspPorts {
    pub(super) fn rr3_new(bus: Arc<Mutex<Bus>>, input: Rr3EspInput) -> Self {
        Self {
            bus,
            input,
            user_text: String::new(),
            wake_input: None,
            reply_text: String::new(),
            ack: false,
            actions: Vec::new(),
            acted: 0,
            base: (0, 0),
            want_ms: 0,
            pcm_bytes: 0,
            tts_started: false,
            stream_fail: false,
            last_err: None,
        }
    }

    pub(super) fn user_text(&self) -> &str {
        &self.user_text
    }

    pub(super) fn reply_text(&self) -> &str {
        &self.reply_text
    }

    pub(super) fn acted(&self) -> usize {
        self.acted
    }

    pub(super) fn want_ms(&self) -> u64 {
        self.want_ms
    }

    pub(super) fn pcm_bytes(&self) -> usize {
        self.pcm_bytes
    }

    pub(super) fn is_ack(&self) -> bool {
        self.ack
    }

    pub(super) fn last_err(&self) -> Option<&str> {
        self.last_err.as_deref()
    }

    /// 停播判定：取消/本地 stop 为正常 Stopped；否则 tts_fail 增量即播放失败。
    fn rr3_stopped_ack(&self, cancel: &Rr3CancelToken) -> Result<Rr3PlayAck, Rr3PortErr> {
        let failed = lock_bus(&self.bus).st.stats.tts_fail > self.base.1;
        if rr3_cancelled(&self.bus, cancel) || !failed {
            Ok(Rr3PlayAck::Stopped)
        } else {
            Err(Rr3PortErr::new(Rr3ErrKind::Unknown))
        }
    }

    pub(super) fn rr3_live(&self, cancel: &Rr3CancelToken) -> Result<(), Rr3PortErr> {
        if cancel.poll(now_ms()).is_some() || rr3_stop_flag(&self.bus) {
            return Err(Rr3PortErr::new(Rr3ErrKind::Cancelled));
        }
        Ok(())
    }

    fn rr3_log_event(&mut self, ev: Rr3RunEvent) {
        match ev {
            Rr3RunEvent::StageRetry(stage, n) => rr3_warn(
                "dialog",
                &format!(
                    "{} 第 {n} 次失败（{}），{}ms 后重试",
                    stage.name(),
                    self.last_err.as_deref().unwrap_or("-"),
                    rr_dialog_runner::RR3_BACKOFF_MS
                ),
            ),
            Rr3RunEvent::StageFail(stage, code) => rr3_warn(
                "dialog",
                &format!("{} 段失败（{}）", stage.name(), code.name()),
            ),
            _ => {}
        }
    }
}

impl Rr3TurnPorts for Rr3EspPorts {
    fn clock_ms(&self) -> u64 {
        now_ms()
    }

    fn asr(
        &mut self,
        _pcm: &[u8],
        budget_ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<String, Rr3PortErr> {
        self.rr3_asr_port(budget_ms, cancel)
    }

    fn intent(
        &mut self,
        text: &str,
        _budget_ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<Rr3ActSet, Rr3PortErr> {
        self.rr3_intent_port(text, cancel)
    }

    fn llm(
        &mut self,
        text: &str,
        budget_ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<String, Rr3PortErr> {
        self.rr3_llm_port(text, budget_ms, cancel)
    }

    fn tts(
        &mut self,
        unit: &str,
        budget_ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<u32, Rr3PortErr> {
        self.rr3_live(cancel)?;
        self.base = rr3_play_base(&self.bus);
        match rr3_tts_open(&self.bus, unit, budget_ms) {
            Ok((pcm, want_ms)) => {
                crate::mem::rr3_heap_mark("tts", "stream-ok");
                self.pcm_bytes = pcm;
                self.want_ms = want_ms;
                self.tts_started = true;
                Ok(want_ms as u32)
            }
            Err(crate::cloud::Rr3TtsErr::Cloud(kind, raw)) => {
                rr3_face(&self.bus, "idle");
                self.last_err = Some(raw);
                Err(Rr3PortErr::new(kind))
            }
            Err(crate::cloud::Rr3TtsErr::Config(raw)) => {
                rr3_face(&self.bus, "idle");
                self.last_err = Some(raw);
                Err(Rr3PortErr::new(Rr3ErrKind::Unknown))
            }
            Err(crate::cloud::Rr3TtsErr::Playback(raw)) => {
                // 已起播后的整形/收尾失败交 Play 段判 PlaybackFail（保持错误码不丢）。
                rr3_face(&self.bus, "idle");
                rr3_warn("dialog", &format!("TTS 流式整形失败（已起播）: {raw}"));
                self.last_err = Some(raw);
                self.stream_fail = true;
                self.tts_started = true;
                Ok(1)
            }
        }
    }

    fn play(
        &mut self,
        _trace: u64,
        _unit: u32,
        _total: u32,
        ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<Rr3PlayAck, Rr3PortErr> {
        if self.stream_fail {
            rr3_face(&self.bus, "idle");
            return Err(Rr3PortErr::new(Rr3ErrKind::Unknown));
        }
        if !self.tts_started {
            return Ok(Rr3PlayAck::Played);
        }
        let verdict = rr3_wait_play(&self.bus, self.base, u64::from(ms), cancel);
        match verdict {
            Rr3Wait::Played => {
                super::rr3_face_temp(&self.bus, "happy", 2000);
                rr3_info(
                    "dialog",
                    &format!("播报完成 pcm={}B 应播={}ms", self.pcm_bytes, self.want_ms),
                );
                Ok(Rr3PlayAck::Played)
            }
            Rr3Wait::Stopped => {
                super::rr3_face_temp(&self.bus, "surprised", 1500);
                self.rr3_stopped_ack(cancel)
            }
            Rr3Wait::Timeout => {
                super::rr3_face_temp(&self.bus, "sad", 2500);
                Ok(Rr3PlayAck::Timeout)
            }
        }
    }

    fn stop_playout(
        &mut self,
        _trace: u64,
        _seal: bool,
        _wait_ms: u32,
    ) -> Result<Rr3StopAck, Rr3PortErr> {
        let stopped = self.tts_started;
        if stopped {
            crate::playout::rr3_play_abort();
            if !rr3_wait_fail(&self.bus, self.base) {
                rr3_info("dialog", "停播后 tts_fail 未在 50ms 内收敛");
            }
        }
        Ok(Rr3StopAck {
            stopped,
            played_ms: 0,
        })
    }

    fn actions(&mut self, acts: &[Rr3Action], cancel: &Rr3CancelToken) -> Result<(), Rr3PortErr> {
        self.rr3_live(cancel)?;
        for action in acts {
            rr3_move_pan(&self.bus, u32::from(action.id));
            self.acted += 1;
        }
        Ok(())
    }

    fn verify(
        &mut self,
        _req: &Rr3VerifyReq,
        cancel: &Rr3CancelToken,
    ) -> Result<Rr3VerifyAck, Rr3PortErr> {
        self.rr3_live(cancel)?;
        if self.acted == 0 {
            Ok(Rr3VerifyAck::Verified)
        } else {
            Ok(Rr3VerifyAck::Skipped)
        }
    }

    fn emit(&mut self, ev: Rr3RunEvent) {
        self.rr3_log_event(ev);
    }

    fn wait_ms(&mut self, ms: u32, cancel: &Rr3CancelToken) -> Result<(), Rr3PortErr> {
        let end = now_ms().saturating_add(u64::from(ms));
        loop {
            self.rr3_live(cancel)?;
            if now_ms() >= end {
                return Ok(());
            }
            rr3_beat_dialog();
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 轮末机制记录（JSON 与可读行）供 `turn.rs` 打印（同 host 口径）。
pub(super) fn rr3_print_record(r: &Rr3TurnRecord) {
    rr3_info(
        "dialog",
        &format!(
            "{} | {}",
            super::mech::rr3_record_line(r),
            super::mech::rr3_record_json(r)
        ),
    );
}
