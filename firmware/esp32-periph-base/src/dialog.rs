// SPDX-License-Identifier: Apache-2.0
//! 对话入口与公共面（N-19 拆分为控制面/执行面/播报面）：
//! - [`mech`]：ESP 对话机制控制面（错误码映射、阶段闸门、事件结果消费、机制记录）；
//! - [`turn`]：整轮编排（ASR → 唤醒门 → 意图 → LLM → 播报 → 收口记账）；
//! - [`speak`]：播报段（TTS 流式 → 播放环 → 等待播完 → 表情回落）。
//!
//! 线程归 cloud worker（与 TTS 朗读共用一条 24 KB TLS 栈——真板内存门实测独立 dialog
//! 线程把 free heap 压到 18 KB，httpd 起栈失败）。分工：VAD/切段在 mic（audio-in），
//! 本模块只吃已完成的一段 16 kHz 单声道 PCM；三跳请求体/应答解析全部走
//! [`rr_cloud_proto`] 共享纯函数，传输走 [`crate::cloud`] 的 `esp_http_client` 面
//! （不引第二份 HTTP 栈）。

use std::sync::{Arc, Mutex};

use rr_autonomy::Rr3Task;

use crate::board::MIC_SR_HZ;
use crate::state::{rr3_expr_set, Bus};

/// `/api/board/dialog` body → 单声道 PCM：接受 16 kHz mono WAV 或裸 s16le；
/// 立体声/异采样率显式拒（板侧不做重采样，避免把错误输入送云端）。
pub(crate) fn rr3_dialog_body(body: &[u8]) -> Result<Vec<i16>, String> {
    let (rate, channels, data) = match rr_audio_mech::rr3_wav_pcm(body) {
        Ok(Some(wav)) => (wav.sample_rate, wav.channels, wav.data),
        Ok(None) => (MIC_SR_HZ, 1u16, body),
        Err(e) => return Err(format!("WAV 不合法: {e}")),
    };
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

/// 表情切换（listen/think/talk/idle 四态；未知名由机制件兜底 idle）。
pub(super) fn rr3_face(bus: &Arc<Mutex<Bus>>, expr: &str) {
    rr3_expr_set(bus, expr);
}

/// 一轮内的进度心跳（ASR/LLM/TTS 各段之间与播放等待）。
pub(super) fn rr3_beat_dialog() {
    crate::autonomy::rr3_beat(Rr3Task::Dialog);
}

/// 文本上限（按 UTF-8 字符边界截断；TTS 输入与 `/say` 同门）。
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

mod mech;
mod speak;
mod stage;
mod turn;
pub(crate) use turn::{rr3_turn, rr3_turn_spool};

#[cfg(test)]
mod tests;
