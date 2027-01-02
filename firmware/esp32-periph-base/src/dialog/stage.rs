// SPDX-License-Identifier: Apache-2.0
//! 对话阶段执行面（N-19 自 `turn.rs` 拆出；R2-d 改单次尝试）：ASR/LLM 云调用
//! （保留结构化错误 kind）、spool 段校验/释放、意图动作下发；编排/重试/预算
//! 全归共享 `rr-dialog-runner`。

use std::sync::{Arc, Mutex};

use rr_cloud_proto::{Rr3ErrKind, Rr3TransportError, RR3_CONTRACT_LLM_MAX_TOKENS};

use crate::board::MIC_SR_HZ;
use crate::log::rr3_warn;
use crate::state::{lock_bus, push_job, Bus, Job};

/// 系统人设（策略量；回答短、口语化，避免 TTS 长文本）。
const RR3_SYSTEM_PROMPT: &str = "你是桌面机器人小R，用简短口语化的中文回答，一般不超过50字。";
/// 释放 spool 段并点名失败（释放失败会让后续语音段被背压拒绝，不得静默吞）。
pub(super) fn rr3_spool_release() {
    if let Err(e) = crate::spool::rr3_spool_clear() {
        rr3_warn(
            "dialog",
            &format!("spool 段释放失败: {e}（后续语音段将被背压拒绝）"),
        );
    }
}

/// 上传前校验：CRC 不符或写线程异常都不送云端（损坏音频只会在云端得到错文本）。
pub(super) fn rr3_spool_gate() -> Result<(), String> {
    if crate::spool::rr3_spool_verify()? {
        return Ok(());
    }
    Err("spool 段 CRC 不符，弃轮（记录已清理）".into())
}

/// ASR 段（内存）：PCM 切片 → 4 KB 边转边写 → 识别文本（单次尝试，预算注入）。
pub(super) fn rr3_asr_stage(pcm: &[i16], budget_ms: u32) -> Result<String, Rr3TransportError> {
    let mut src = crate::cloud::Rr3SliceSrc::rr3_new(pcm);
    rr3_asr_upload(pcm.len() * 2, &mut src, budget_ms)
}

/// ASR 段（spool）：按记录长度从 flash 分块读 → 同一份 multipart 上行。
pub(super) fn rr3_asr_spool(
    info: rr_audio_mech::Rr3SegInfo,
    budget_ms: u32,
) -> Result<String, Rr3TransportError> {
    let mut src = crate::cloud::Rr3SpoolSrc::rr3_new(info.len);
    rr3_asr_upload(info.len as usize, &mut src, budget_ms)
}

fn rr3_cfg_err(e: impl std::fmt::Display) -> Rr3TransportError {
    Rr3TransportError::rr3_new(Rr3ErrKind::Unknown, 0, format!("云配置缺席: {e}"))
}

/// ASR 公共段：同一份 multipart 计划 + 单次传输（源不同，字节契约一致）。
fn rr3_asr_upload(
    bytes: usize,
    src: &mut dyn crate::cloud::Rr3PcmSrc,
    budget_ms: u32,
) -> Result<String, Rr3TransportError> {
    let cfg = crate::cloud::rr3_dialog_cfg().map_err(rr3_cfg_err)?;
    let boundary = format!("rr3{:08x}", crate::state::esp_random_u32());
    let plan =
        rr_cloud_proto::rr3_asr_plan(&cfg.asr_model, bytes, MIC_SR_HZ, &boundary, Some("zh"));
    let ctype = format!("multipart/form-data; boundary={boundary}");
    let url = format!(
        "{}/audio/transcriptions",
        crate::cloud::rr3_api_root(&cfg.base)
    );
    let req = crate::cloud::Rr3AsrReq {
        interface: "识别接口",
        url: &url,
        key: &cfg.key,
        content_type: &ctype,
        plan: &plan,
        max_body: crate::cloud::MAX_JSON,
        budget_ms,
    };
    let resp = crate::cloud::rr3_post_asr(&req, src)?;
    rr_cloud_proto::rr3_asr_text(&resp)
        .map_err(|m| Rr3TransportError::rr3_new(Rr3ErrKind::BadJson, 0, m))
}

/// LLM 段：user_text → OpenAI 兼容补全 → 回复文本（单次尝试，错误保留 kind）。
pub(super) fn rr3_llm_stage(text: &str, budget_ms: u32) -> Result<String, Rr3TransportError> {
    let cfg = crate::cloud::rr3_dialog_cfg().map_err(rr3_cfg_err)?;
    let messages = [
        ("system".to_string(), RR3_SYSTEM_PROMPT.to_string()),
        ("user".to_string(), text.to_string()),
    ];
    let body =
        rr_cloud_proto::rr3_chat_body(&cfg.llm_model, &messages, RR3_CONTRACT_LLM_MAX_TOKENS);
    let url = format!("{}/chat/completions", cfg.llm_base.trim_end_matches('/'));
    let resp = crate::cloud::rr3_post_once(
        "大模型接口",
        &url,
        &cfg.llm_key,
        &body,
        "application/json",
        crate::cloud::MAX_JSON,
        budget_ms,
    )?;
    rr_cloud_proto::rr3_reply_text(&resp).ok_or_else(|| {
        Rr3TransportError::rr3_new(Rr3ErrKind::BadJson, 0, "大模型应答形状不符".to_string())
    })
}

/// 意图动作执行：单个舵机角度 → pan 移动作业（停掉自主漫游，应答优先）。
pub(super) fn rr3_move_pan(bus: &Arc<Mutex<Bus>>, deg: u32) {
    lock_bus(bus).st.wander_on = false;
    push_job(
        bus,
        Job::Move {
            pan: Some(deg),
            tilt: None,
        },
    );
}
