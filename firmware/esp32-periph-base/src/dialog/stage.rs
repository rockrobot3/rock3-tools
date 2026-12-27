// SPDX-License-Identifier: Apache-2.0
//! 对话阶段执行面（N-19 自 `turn.rs` 拆出）：ASR/LLM 云调用（保留结构化错误
//! kind）、spool 段校验/释放、意图动作下发；编排与机制收口留在 `turn.rs`。

use std::sync::{Arc, Mutex};

use rr_cloud_proto::{Rr3ErrKind, Rr3TransportError, RR3_CONTRACT_LLM_MAX_TOKENS};
use rr_intent_mech::Rr3IntentAction;

use crate::board::MIC_SR_HZ;
use crate::state::{lock_bus, push_job, Bus, Job};

/// 系统人设（策略量；回答短、口语化，避免 TTS 长文本）。
const RR3_SYSTEM_PROMPT: &str = "你是桌面机器人小R，用简短口语化的中文回答，一般不超过50字。";
/// 释放 spool 段并点名失败（释放失败会让后续语音段被背压拒绝，不得静默吞）。
pub(super) fn rr3_spool_release() {
    if let Err(e) = crate::spool::rr3_spool_clear() {
        println!("[dialog] spool 段释放失败: {e}（后续语音段将被背压拒绝）");
    }
}

/// 上传前校验：CRC 不符或写线程异常都不送云端（损坏音频只会在云端得到错文本）。
pub(super) fn rr3_spool_gate() -> Result<(), String> {
    if crate::spool::rr3_spool_verify()? {
        return Ok(());
    }
    Err("spool 段 CRC 不符，弃轮（记录已清理）".into())
}

/// ASR 段（内存）：PCM 切片 → 4 KB 边转边写 → 识别文本。
pub(super) fn rr3_asr_stage(pcm: &[i16]) -> Result<String, Rr3TransportError> {
    let mut src = crate::cloud::Rr3SliceSrc::rr3_new(pcm);
    rr3_asr_upload(pcm.len() * 2, &mut src)
}

/// ASR 段（spool）：按记录长度从 flash 分块读 → 同一份 multipart 上行。
pub(super) fn rr3_asr_spool(info: rr_audio_mech::Rr3SegInfo) -> Result<String, Rr3TransportError> {
    let mut src = crate::cloud::Rr3SpoolSrc::rr3_new(info.len);
    rr3_asr_upload(info.len as usize, &mut src)
}

fn rr3_cfg_err(e: impl std::fmt::Display) -> Rr3TransportError {
    Rr3TransportError::rr3_new(Rr3ErrKind::Unknown, 0, format!("云配置缺席: {e}"))
}

/// ASR 公共段：同一份 multipart 计划 + 传输（源不同，字节契约一致）。
fn rr3_asr_upload(
    bytes: usize,
    src: &mut dyn crate::cloud::Rr3PcmSrc,
) -> Result<String, Rr3TransportError> {
    let cfg = crate::cloud::rr3_dialog_cfg().map_err(rr3_cfg_err)?;
    let boundary = format!("rr3{:08x}", crate::state::esp_random_u32());
    let plan =
        rr_cloud_proto::rr3_asr_plan(&cfg.asr_model, bytes, MIC_SR_HZ, &boundary, Some("zh"));
    let ctype = format!("multipart/form-data; boundary={boundary}");
    let url = format!("{}/v1/audio/transcriptions", cfg.base.trim_end_matches('/'));
    let resp = crate::cloud::rr3_post_asr(
        "识别接口",
        &url,
        &cfg.key,
        &ctype,
        &plan,
        src,
        crate::cloud::MAX_JSON,
    )?;
    rr_cloud_proto::rr3_asr_text(&resp)
        .map_err(|m| Rr3TransportError::rr3_new(Rr3ErrKind::BadJson, 0, m))
}

/// LLM 段：user_text → OpenAI 兼容补全 → 回复文本（错误保留结构化 kind）。
pub(super) fn rr3_llm_stage(text: &str) -> Result<String, Rr3TransportError> {
    let cfg = crate::cloud::rr3_dialog_cfg().map_err(rr3_cfg_err)?;
    let messages = [
        ("system".to_string(), RR3_SYSTEM_PROMPT.to_string()),
        ("user".to_string(), text.to_string()),
    ];
    let body =
        rr_cloud_proto::rr3_chat_body(&cfg.llm_model, &messages, RR3_CONTRACT_LLM_MAX_TOKENS);
    let url = format!("{}/chat/completions", cfg.llm_base.trim_end_matches('/'));
    let resp = crate::cloud::rr3_post_retry(
        "大模型接口",
        &url,
        &cfg.key,
        &body,
        "application/json",
        crate::cloud::MAX_JSON,
    )?;
    rr_cloud_proto::rr3_reply_text(&resp).ok_or_else(|| {
        Rr3TransportError::rr3_new(Rr3ErrKind::BadJson, 0, "大模型应答形状不符".to_string())
    })
}

/// 意图动作执行：servo → 推 pan 移动作业；relay 在 S3 无执行面，如实点名跳过。
pub(super) fn rr3_apply_actions(bus: &Arc<Mutex<Bus>>, actions: &[Rr3IntentAction]) -> usize {
    let mut acted = 0usize;
    for action in actions {
        let Some(deg) = action.rr3_angle_deg().and_then(|a| u32::try_from(a).ok()) else {
            println!(
                "[dialog] 意图动作跳过 topic={}（S3 无 relay 执行面或角非法）",
                action.rr3_topic()
            );
            continue;
        };
        lock_bus(bus).st.wander_on = false; // 外部点名优先，自主扫摆让位
        push_job(
            bus,
            Job::Move {
                pan: Some(deg),
                tilt: None,
            },
        );
        acted += 1;
    }
    acted
}
