// SPDX-License-Identifier: Apache-2.0
//! ESP 云端 ASR/唤醒/意图/LLM 端口（R2-d 自 `ports.rs` 拆出）：单次尝试 +
//! 结构化 kind 透传；唤醒门/意图提取/补全裁剪与旧链路逐字同义。

use std::sync::Mutex;

use rr_cloud_proto::{Rr3ErrKind, RR3_CONTRACT_REPLY_MAX_BYTES};
use rr_dialog_runner::{Rr3ActSet, Rr3Action, Rr3CancelToken, Rr3PortErr};
use rr_intent_mech::wake::{rr3_wake_decide, Rr3WakeAction};

use super::ports::{Rr3EspInput, Rr3EspPorts};
use super::stage::{
    rr3_asr_spool, rr3_asr_stage, rr3_llm_stage, rr3_spool_gate, rr3_spool_release,
};
use super::{rr3_cap_text, S3_WAKE_CFG};
use crate::log::rr3_info;
use crate::state::now_ms;

/// 最近一次唤醒命中时刻（ms；`None` = 从未唤醒）。cloud worker 单线程调用；
/// xtensa 无 64 位原子，故用 `Mutex` 而非 `AtomicU64`。
static LAST_WAKE_MS: Mutex<Option<u64>> = Mutex::new(None);

impl Rr3EspPorts {
    /// ASR 端口：单次上传（内存/spool），空文本与唤醒窗忽略折空串落 NoSpeech。
    pub(super) fn rr3_asr_port(
        &mut self,
        budget_ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<String, Rr3PortErr> {
        self.rr3_live(cancel)?;
        let res = self.rr3_asr_run(budget_ms);
        let text = match res {
            Ok(t) => t,
            Err(e) => {
                self.last_err = Some(e.raw);
                return Err(Rr3PortErr::new(e.kind));
            }
        };
        self.rr3_live(cancel)?;
        crate::mem::rr3_heap_mark("dialog", "asr-ok");
        self.rr3_asr_text(text)
    }

    /// 意图端口：本地规则提取动作（不触云），舵机动作入集合供 actions 段执行。
    pub(super) fn rr3_intent_port(
        &mut self,
        text: &str,
        cancel: &Rr3CancelToken,
    ) -> Result<Rr3ActSet, Rr3PortErr> {
        self.rr3_live(cancel)?;
        let input = self.rr3_intent_input(text);
        self.actions = rr_intent_mech::rr3_extract_actions(&input);
        let mut set = Rr3ActSet::empty();
        for action in &self.actions {
            let Some(deg) = action.rr3_angle_deg().and_then(|a| i32::try_from(a).ok()) else {
                rr3_info(
                    "dialog",
                    &format!(
                        "意图动作跳过 topic={}（S3 无 relay 执行面或角非法）",
                        action.rr3_topic()
                    ),
                );
                continue;
            };
            // 意图词表给的是逻辑角（左 70/中 90/右 110），动作执行面吃物理 raw；
            // 经板侧同一套 ui→raw 映射换算（左 94/中 114/右 134），否则中位偏左
            // 24°、左档直接越出行程 [84,144] 被拒（2026-12-31 验收实录同源缺陷）。
            let raw = match crate::board::ui_to_raw(crate::servo::Axis::Pan, deg) {
                Ok(v) => v,
                Err(e) => {
                    rr3_info("dialog", &format!("意图动作跳过：{e}"));
                    continue;
                }
            };
            let pushed = set.rr3_push(Rr3Action {
                id: raw as u16,
                arg: 0,
            });
            if !pushed {
                rr3_info(
                    "dialog",
                    &format!(
                        "意图动作超集上限 4，丢弃 topic={} deg={deg}",
                        action.rr3_topic()
                    ),
                );
            }
        }
        Ok(set)
    }

    /// LLM 端口：唤醒固定应答直回；其余单次补全并裁剪到契约回复上限。
    pub(super) fn rr3_llm_port(
        &mut self,
        text: &str,
        budget_ms: u32,
        cancel: &Rr3CancelToken,
    ) -> Result<String, Rr3PortErr> {
        self.rr3_live(cancel)?;
        if self.ack {
            return Ok(self.reply_text.clone());
        }
        let input = self.rr3_intent_input(text);
        let res = rr3_llm_stage(&input, budget_ms);
        self.rr3_live(cancel)?;
        match res {
            Ok(raw) => {
                let reply = rr3_cap_text(&raw, RR3_CONTRACT_REPLY_MAX_BYTES as usize);
                crate::mem::rr3_heap_mark("dialog", "llm-ok");
                self.reply_text = reply.clone();
                Ok(reply)
            }
            Err(e) => {
                self.last_err = Some(e.raw);
                Err(Rr3PortErr::new(e.kind))
            }
        }
    }

    fn rr3_asr_run(&mut self, budget_ms: u32) -> Result<String, rr_cloud_proto::Rr3TransportError> {
        match &self.input {
            Rr3EspInput::Mem(pcm) => rr3_asr_stage(pcm, budget_ms),
            Rr3EspInput::Spool(info) => {
                let rc = match rr3_spool_gate() {
                    Ok(()) => rr3_asr_spool(*info, budget_ms),
                    Err(why) => Err(rr_cloud_proto::Rr3TransportError::rr3_new(
                        Rr3ErrKind::Unknown,
                        0,
                        why,
                    )),
                };
                rr3_spool_release();
                rc
            }
        }
    }

    fn rr3_asr_text(&mut self, text: String) -> Result<String, Rr3PortErr> {
        self.user_text = text.clone();
        if text.trim().is_empty() {
            rr3_info("dialog", "识别为空文本，弃轮");
            return Ok(String::new());
        }
        if self.rr3_wake_gate(&text) {
            return Ok(String::new());
        }
        Ok(text)
    }

    /// 唤醒门控：窗外忽略 → true（折空串落 NoSpeech）；命中定应答/LLM 输入。
    fn rr3_wake_gate(&mut self, text: &str) -> bool {
        let now = now_ms();
        let last = *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner());
        match rr3_wake_decide(text, &S3_WAKE_CFG, now, last) {
            Rr3WakeAction::Ignore => {
                rr3_info("dialog", &format!("未命中唤醒词，静默（ASR='{text}'）"));
                true
            }
            Rr3WakeAction::Ack => {
                *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner()) = Some(now);
                self.ack = true;
                self.reply_text = S3_WAKE_CFG.ack.clone();
                false
            }
            Rr3WakeAction::Command(cmd) => {
                *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner()) = Some(now);
                rr3_info("dialog", &format!("唤醒命中，命令='{cmd}'"));
                self.wake_input = Some(cmd);
                false
            }
            Rr3WakeAction::FollowUp => {
                *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner()) = Some(now);
                self.wake_input = Some(text.to_string());
                false
            }
        }
    }

    fn rr3_intent_input(&self, text: &str) -> String {
        self.wake_input.clone().unwrap_or_else(|| text.to_string())
    }
}
