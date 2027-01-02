// SPDX-License-Identifier: Apache-2.0
//! 语音段 → 网关上行桥：VAD 语音段按 20 ms 单声道块组 AudioUp 帧入有界队列，
//! 收段组 UtterEnd（携带时长）；网关未 Ready 时返回 false，由语音层回落本地闭环。

use std::sync::{Arc, Mutex};

use rr_gateway_proto::{rr3_gw_audio_up, rr3_gw_utter_end, Rr3GwDoa, RR3_GW_PCM_CHUNK};

use super::{rr3_gw_live, rr3_gw_up_push, GW_SEQ_END, GW_SEQ_UP};
use crate::log::rr3_info;
use crate::state::{rr3_expr_set, Bus};
use std::sync::atomic::Ordering;

/// 语音起音：网关就绪则进入网关上送（返回 true），否则本地闭环兜底（false）。
pub(crate) fn rr3_gw_begin(bus: &Arc<Mutex<Bus>>) -> bool {
    if !rr3_gw_live() {
        return false;
    }
    rr3_info(
        "gw",
        "语音段经局域网网关上送（VAD+DoA 板侧，ASR/LLM/TTS 网关侧）",
    );
    crate::state::rr3_expr_set(bus, "listen");
    true
}

/// 上送一块单声道 16 kHz s16 PCM（≤ 640B/帧，超长自动切片）。
pub(crate) fn rr3_gw_block(_bus: &Arc<Mutex<Bus>>, doa: Rr3GwDoa, mono: &[i16]) {
    if !rr3_gw_live() {
        return;
    }
    let max_s = RR3_GW_PCM_CHUNK / 2;
    let mut pcm = [0u8; RR3_GW_PCM_CHUNK];
    let mut frame = [0u8; 8 + 1 + RR3_GW_PCM_CHUNK];
    for chunk in mono.chunks(max_s) {
        for (i, s) in chunk.iter().enumerate() {
            pcm[i * 2..i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        }
        let n = chunk.len() * 2;
        let seq = GW_SEQ_UP.fetch_add(1, Ordering::Relaxed) as u16;
        let Ok(len) = rr3_gw_audio_up(seq, doa, &pcm[..n], &mut frame) else {
            continue;
        };
        rr3_gw_up_push(frame[..len].to_vec());
    }
}

/// 收段：发 UtterEnd（时长 ms）；网关已断则回落 idle，不让表情卡在思考态。
pub(crate) fn rr3_gw_end(bus: &Arc<Mutex<Bus>>, dur_ms: u32) {
    if !rr3_gw_live() {
        rr3_expr_set(bus, "idle");
        return;
    }
    let mut buf = [0u8; 16];
    let seq = GW_SEQ_END.fetch_add(1, Ordering::Relaxed) as u16;
    let Ok(len) = rr3_gw_utter_end(seq, dur_ms, &mut buf) else {
        return;
    };
    rr3_gw_up_push(buf[..len].to_vec());
    rr3_expr_set(bus, "think");
    rr3_info(
        "gw",
        &format!("语音段结束 {dur_ms}ms，已发 UtterEnd seq={seq}"),
    );
}
