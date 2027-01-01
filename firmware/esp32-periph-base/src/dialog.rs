// SPDX-License-Identifier: Apache-2.0
//! 对话入口与公共面（N-19 拆分为控制面/执行面/播报面；N-33 加本地闭环）：
//! - [`mech`]：ESP 对话机制控制面（错误码映射、阶段闸门、事件结果消费、机制记录）；
//! - [`local`]：voice-local 本地闭环（VAD 唤醒/桥文本 → OLED 表情 + 舵机应答）；
//! - [`turn`]：云全链整轮编排（ASR → 唤醒门 → 意图 → LLM → 播报 → 收口记账）；
//! - [`speak`]：播报段（TTS 流式 → 播放环 → 等待播完 → 表情回落）。
//!
//! 线程归 cloud worker（与 TTS 朗读共用一条 24 KB TLS 栈——真板内存门实测独立 dialog
//! 线程把 free heap 压到 18 KB，httpd 起栈失败）。分工：VAD/切段在 mic（audio-in），
//! 本模块只吃已完成的一段 16 kHz 单声道 PCM；三跳请求体/应答解析全部走
//! [`rr_cloud_proto`] 共享纯函数，传输走 [`crate::cloud`] 的 `esp_http_client` 面
//! （不引第二份 HTTP 栈）。

#[cfg(feature = "voice-local")]
use std::sync::LazyLock;
use std::sync::{Arc, Mutex};

#[cfg(feature = "cloud")]
use rr_autonomy::Rr3Task;
#[cfg(feature = "voice-local")]
use rr_intent_mech::wake::Rr3WakeCfg;

#[cfg(feature = "cloud")]
use crate::board::MIC_SR_HZ;
use crate::state::{rr3_expr_set, Bus};
#[cfg(feature = "cloud")]
use rr_dialog_mech::Rr3ErrorCode;

/// 唤醒配置：与 classic `rock3-modules/rr3-brain/config.toml` 的 `[rr3-brain.wake]`
/// 同值（enable=true、短语表、ack、30s 跟进窗）；本地闭环与云全链共用。
#[cfg(feature = "voice-local")]
pub(super) static S3_WAKE_CFG: LazyLock<Rr3WakeCfg> = LazyLock::new(|| Rr3WakeCfg {
    enable: true,
    phrases: vec!["你好洛克".to_string(), "你好老师".to_string()],
    ack: "我在呢，有什么可以帮您？".to_string(),
    followup_ms: 30_000,
});

/// `/api/board/dialog` body → 单声道 PCM：接受 16 kHz mono WAV 或裸 s16le；
/// 立体声/异采样率显式拒（板侧不做重采样，避免把错误输入送云端）。
#[cfg(feature = "cloud")]
fn rr3_dialog_wav(body: &[u8]) -> Result<(u32, u16, &[u8]), String> {
    match rr_audio_mech::rr3_wav_pcm(body) {
        Ok(Some(wav)) => Ok((wav.sample_rate, wav.channels, wav.data)),
        Ok(None) => Ok((MIC_SR_HZ, 1u16, body)),
        Err(e) => Err(format!("WAV 不合法: {e}")),
    }
}

#[cfg(feature = "cloud")]
pub(crate) fn rr3_dialog_body(body: &[u8]) -> Result<Vec<i16>, String> {
    let (rate, channels, data) = rr3_dialog_wav(body)?;
    if rate != MIC_SR_HZ {
        return Err(format!("采样率 {rate} ≠ {MIC_SR_HZ}"));
    }
    if channels != 1 {
        return Err(format!("声道 {channels} ≠ 1（对话端点只收单声道）"));
    }
    if data.len() < 2 || data.len() % 2 != 0 {
        return Err("PCM 空或非整样本".into());
    }
    Ok(data
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect())
}

/// 表情切换（未知名由机制件兜底 idle）。
pub(super) fn rr3_face(bus: &Arc<Mutex<Bus>>, expr: &str) {
    rr3_expr_set(bus, expr);
}

/// 临时表情：到点自动回落 idle（成功 happy / 出错 sad|confused / 被打断 surprised）。
pub(super) fn rr3_face_temp(bus: &Arc<Mutex<Bus>>, expr: &str, hold_ms: u64) {
    crate::state::rr3_expr_temp(bus, expr, hold_ms);
}

/// 错误码 → 表情（驱动/链路类 sad，解析/语音类 confused，配置/配额类 dizzy）。
#[cfg(feature = "cloud")]
pub(super) fn rr3_fail_face(code: Rr3ErrorCode) -> &'static str {
    match code {
        Rr3ErrorCode::ParseError
        | Rr3ErrorCode::AsrBad
        | Rr3ErrorCode::NoSpeech
        | Rr3ErrorCode::Noise => "confused",
        Rr3ErrorCode::Quota | Rr3ErrorCode::TtsUnsupported => "dizzy",
        Rr3ErrorCode::LowBattery => "scared",
        _ => "sad",
    }
}

/// 一轮内的进度心跳（ASR/LLM/TTS 各段之间与播放等待）。
#[cfg(feature = "cloud")]
pub(super) fn rr3_beat_dialog() {
    crate::autonomy::rr3_beat(Rr3Task::Dialog);
}

/// 文本上限（按 UTF-8 字符边界截断；TTS 输入与 `/say` 同门）。
#[cfg(feature = "cloud")]
pub(super) fn rr3_cap_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() + ch.len_utf8() > max {
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(feature = "voice-local")]
mod local;
#[cfg(feature = "voice-local")]
mod local_plan;
mod mech;
#[cfg(feature = "cloud")]
mod ports;
#[cfg(feature = "cloud")]
mod ports_llm;
#[cfg(feature = "cloud")]
mod speak;
#[cfg(feature = "cloud")]
mod stage;
#[cfg(feature = "cloud")]
mod turn;
#[cfg(feature = "voice-local")]
pub(crate) use local::{rr3_local_end, rr3_local_text, rr3_local_wake};
#[cfg(feature = "cloud")]
pub(crate) use speak::rr3_dialog_stop;
#[cfg(feature = "cloud")]
pub(crate) use turn::{rr3_turn, rr3_turn_spool};

#[cfg(all(test, feature = "cloud"))]
mod tests;
