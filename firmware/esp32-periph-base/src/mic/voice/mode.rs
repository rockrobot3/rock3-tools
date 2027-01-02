// SPDX-License-Identifier: Apache-2.0
//! 语音段承载方式选择与缓冲分配（N-33）：云档 PSRAM/spool，classic safe
//! voice-local 走本地闭环（只做 VAD 唤醒应答，不驻留语音段）。

#[cfg(feature = "cloud")]
use super::MAX_UTTER_SAMPLES;
use super::{BLOCK_SAMPLES, PRE_ROLL_MEM, PRE_ROLL_SPOOL};
use crate::log::rr3_info;

/// 段承载方式：PSRAM 内存（S3 云全链）/ flash spool（无 PSRAM 云档）/
/// Local（classic safe voice-local：只做 VAD 唤醒应答，不驻留语音段）/ 停用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rr3VoiceMode {
    Off,
    #[cfg_attr(not(feature = "cloud"), allow(dead_code))]
    Mem,
    #[cfg_attr(not(feature = "cloud"), allow(dead_code))]
    Flash,
    Local,
}

/// 预滚窗块数：spool/local 受内部 SRAM 约束只留起音窗（10 块），内存路径 30 块。
pub(super) fn rr3_pre_blocks(mode: Rr3VoiceMode) -> usize {
    if matches!(mode, Rr3VoiceMode::Flash | Rr3VoiceMode::Local) {
        PRE_ROLL_SPOOL
    } else {
        PRE_ROLL_MEM
    }
}

/// 按承载方式分配四块缓冲（PSRAM 优先；Local 用内部堆小窗；Off 全空）。
pub(super) fn rr3_bufs(
    mode: Rr3VoiceMode,
    pre_blocks: usize,
) -> (Vec<i32>, Vec<i16>, Vec<i16>, Vec<i16>) {
    match mode {
        #[cfg(feature = "cloud")]
        Rr3VoiceMode::Mem => (
            crate::psram::rr3_psram_vec(1024),
            crate::psram::rr3_psram_vec(BLOCK_SAMPLES * 3),
            crate::psram::rr3_psram_vec(pre_blocks * BLOCK_SAMPLES + BLOCK_SAMPLES),
            crate::psram::rr3_psram_vec(MAX_UTTER_SAMPLES + BLOCK_SAMPLES),
        ),
        #[cfg(feature = "cloud")]
        Rr3VoiceMode::Flash => (
            crate::psram::rr3_psram_vec(1024),
            crate::psram::rr3_psram_vec(BLOCK_SAMPLES * 3),
            crate::psram::rr3_psram_vec(pre_blocks * BLOCK_SAMPLES + BLOCK_SAMPLES),
            Vec::new(),
        ),
        Rr3VoiceMode::Local => (
            Vec::with_capacity(1024),
            Vec::with_capacity(BLOCK_SAMPLES * 3),
            Vec::with_capacity(pre_blocks * BLOCK_SAMPLES + BLOCK_SAMPLES),
            Vec::new(),
        ),
        Rr3VoiceMode::Off => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
        // 非云档探测面只会返回 Local/Off；Mem/Flash 为云档承载方式，不分配缓冲。
        #[cfg(not(feature = "cloud"))]
        Rr3VoiceMode::Mem | Rr3VoiceMode::Flash => (Vec::new(), Vec::new(), Vec::new(), Vec::new()),
    }
}

/// 承载方式诊断标签（`rr3_heap_mark` 用）。
pub(super) fn rr3_mode_tag(mode: Rr3VoiceMode) -> &'static str {
    match mode {
        Rr3VoiceMode::Mem => "psram",
        Rr3VoiceMode::Flash => "spool",
        Rr3VoiceMode::Local => "local",
        Rr3VoiceMode::Off => "off",
    }
}

/// 承载方式探测：云档 PSRAM 优先、其次 spool；无云档走本地应答闭环。
pub(super) fn rr3_voice_mode() -> Rr3VoiceMode {
    #[cfg(feature = "cloud")]
    {
        if crate::psram::rr3_psram_total() > 0 {
            Rr3VoiceMode::Mem
        } else if crate::spool::rr3_spool_avail() {
            Rr3VoiceMode::Flash
        } else {
            Rr3VoiceMode::Off
        }
    }
    #[cfg(all(not(feature = "cloud"), feature = "voice-local"))]
    {
        if crate::boot::caps::rr3_voice_local_ok() {
            Rr3VoiceMode::Local
        } else {
            Rr3VoiceMode::Off
        }
    }
    #[cfg(all(not(feature = "cloud"), not(feature = "voice-local")))]
    {
        Rr3VoiceMode::Off
    }
}

/// 启动一行点名承载方式（排障入口：看这一行即知走内存、spool 还是本地闭环）。
pub(super) fn rr3_voice_mode_log(mode: Rr3VoiceMode) {
    match mode {
        Rr3VoiceMode::Mem => rr3_info("mic", "语音段走 PSRAM 内存缓冲（600ms 预滚）"),
        Rr3VoiceMode::Flash => rr3_info(
            "mic",
            "PSRAM 未启用 → 语音段流式落 spool（200ms 预滚；上传期新段丢弃并点名）",
        ),
        Rr3VoiceMode::Local => rr3_info(
            "mic",
            "本地语音闭环 voice-local：VAD 唤醒 → OLED 表情/舵机应答（无云；云认知经桥交宿主）",
        ),
        Rr3VoiceMode::Off => rr3_info(
            "mic",
            "本地 VAD/分段停用：PSRAM 未启用且 spool 未装配（S3 查 CONFIG_SPIRAM）",
        ),
    }
}
