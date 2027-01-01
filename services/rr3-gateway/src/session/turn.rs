// SPDX-License-Identifier: Apache-2.0
//! 回合编排：动作下发、LLM 对话、TTS 流式回传与唤醒路由。

use rr_gateway_proto::{rr3_gw_audio_down, Rr3GwType, RR3_GW_PCM_CHUNK};
use rr_intent_mech::wake::{rr3_wake_decide, Rr3WakeAction};
use rr_intent_mech::{rr3_extract_actions, Rr3IntentAction};
use serde_json::json;

use super::{rr3_cut, Rr3Session, RR3_FRAME_BUF, RR3_TURN_TEXT_MAX};
use crate::cloud::Rr3Voice;
use crate::ws::Rr3WsConn;

fn rr3_action_json(a: &Rr3IntentAction) -> serde_json::Value {
    match a {
        Rr3IntentAction::Relay { on } => json!({"kind": "relay", "on": on}),
        Rr3IntentAction::Servo { angle_deg } => {
            json!({"kind": "servo", "angle_deg": angle_deg})
        }
    }
}

fn rr3_seq_inc(v: &mut u16) -> u16 {
    let seq = *v;
    *v = v.wrapping_add(1);
    seq
}

impl Rr3Session {
    pub(super) fn rr3_send_pcm(&mut self, conn: &mut Rr3WsConn, pcm: &[u8]) -> Result<u64, String> {
        let mut buf = [0u8; RR3_FRAME_BUF];
        for chunk in pcm.chunks(RR3_GW_PCM_CHUNK) {
            let seq = rr3_seq_inc(&mut self.down_seq);
            let n = rr3_gw_audio_down(seq, chunk, &mut buf)
                .map_err(|e| format!("下行音频编码失败: {}", e.rr3_as_str()))?;
            conn.rr3_bin(&buf[..n])?;
        }
        Ok((pcm.len() / 32) as u64)
    }

    fn rr3_send_actions(
        &mut self,
        conn: &mut Rr3WsConn,
        seq: u16,
        actions: &[Rr3IntentAction],
    ) -> Result<(), String> {
        for a in actions {
            let v = rr3_action_json(a);
            let act_seq = rr3_seq_inc(&mut self.act_seq);
            self.rr3_send(conn, Rr3GwType::Action, act_seq, &v)?;
            self.rr3_log(&format!("动作下发 seq={seq} {v}"));
        }
        Ok(())
    }

    fn rr3_turn_err(
        &self,
        conn: &mut Rr3WsConn,
        seq: u16,
        code: &str,
        msg: &str,
    ) -> Result<(), String> {
        self.rr3_turn_end(
            conn,
            seq,
            "error",
            json!({"code": code, "msg": rr3_cut(msg, RR3_TURN_TEXT_MAX)}),
        )
    }

    pub(super) fn rr3_say(
        &mut self,
        conn: &mut Rr3WsConn,
        seq: u16,
        voice: &mut dyn Rr3Voice,
        text: &str,
    ) -> Result<(), String> {
        let pcm = match voice.rr3_tts(text) {
            Ok(p) => p,
            Err(e) => {
                self.rr3_log(&format!("TTS 失败: {e}"));
                return self.rr3_turn_err(conn, seq, "tts_fail", &e);
            }
        };
        let ms = self.rr3_send_pcm(conn, &pcm)?;
        self.rr3_log(&format!(
            "回合完成 seq={seq} pcm={}B tts_ms={ms} reply={:?}",
            pcm.len(),
            rr3_cut(text, 80)
        ));
        self.rr3_turn_end(
            conn,
            seq,
            "ok",
            json!({"tts_ms": ms, "text": rr3_cut(text, RR3_TURN_TEXT_MAX)}),
        )
    }

    pub(super) fn rr3_dialog(
        &mut self,
        conn: &mut Rr3WsConn,
        seq: u16,
        voice: &mut dyn Rr3Voice,
        user: &str,
    ) -> Result<(), String> {
        let actions = rr3_extract_actions(user);
        self.rr3_send_actions(conn, seq, &actions)?;
        let reply = match voice.rr3_chat(user) {
            Ok(r) => r,
            Err(e) => {
                self.rr3_log(&format!("LLM 失败: {e}"));
                return self.rr3_turn_err(conn, seq, "llm_fail", &e);
            }
        };
        self.rr3_log(&format!("对话 seq={seq} reply_len={}B", reply.len()));
        self.rr3_say(conn, seq, voice, &reply)
    }

    fn rr3_route(
        &mut self,
        conn: &mut Rr3WsConn,
        seq: u16,
        voice: &mut dyn Rr3Voice,
        text: &str,
    ) -> Result<(), String> {
        let now = self.rr3_ms();
        let action = rr3_wake_decide(text, &self.cfg.wake, now, self.last_wake_ms);
        match action {
            Rr3WakeAction::Ignore => {
                self.rr3_log(&format!("未唤醒静默 seq={seq}"));
                self.rr3_turn_end(conn, seq, "ignored", json!({}))
            }
            Rr3WakeAction::Ack => {
                self.last_wake_ms = Some(now);
                let ack = self.cfg.wake.ack.clone();
                self.rr3_log(&format!("唤醒应答 seq={seq}"));
                self.rr3_say(conn, seq, voice, &ack)
            }
            Rr3WakeAction::Command(cmd) => {
                self.last_wake_ms = Some(now);
                self.rr3_dialog(conn, seq, voice, &cmd)
            }
            Rr3WakeAction::FollowUp => {
                self.last_wake_ms = Some(now);
                self.rr3_dialog(conn, seq, voice, text)
            }
        }
    }

    pub(super) fn rr3_turn(
        &mut self,
        conn: &mut Rr3WsConn,
        seq: u16,
        dur_ms: u32,
        voice: &mut dyn Rr3Voice,
    ) -> Result<(), String> {
        let utter = std::mem::replace(&mut self.utter, super::Rr3Utter::rr3_new());
        if utter.pcm.is_empty() {
            self.rr3_log(&format!("空断句 seq={seq}"));
            return self.rr3_turn_err(conn, seq, "empty_utter", "无音频数据");
        }
        self.rr3_log(&format!(
            "断句 seq={seq} pcm={}B dur={dur_ms}ms doa={:?}",
            utter.pcm.len(),
            utter.doa
        ));
        let text = match voice.rr3_asr(&utter.pcm) {
            Ok(t) => t,
            Err(e) => {
                self.rr3_log(&format!("ASR 失败: {e}"));
                return self.rr3_turn_err(conn, seq, "asr_fail", &e);
            }
        };
        self.rr3_log(&format!("ASR seq={seq} text={text:?}"));
        self.rr3_route(conn, seq, voice, &text)
    }
}
