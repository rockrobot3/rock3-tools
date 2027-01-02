// SPDX-License-Identifier: Apache-2.0
//! 本地语音分段：I2S0 双麦帧 → DC/增益 → 20 ms 块 VAD + DoA → 语音段（PSRAM 堆缓冲）
//! → dialog 队列。
//!
//! 机制复用（零第二份算法）：块能量/时差判向走 [`rr_audio_mech`]，DC 阻断与增益钳位
//! 走 capture 机制件；本件只编排"何时开录 / 何时收段 / DoA 如何落 pan"。
//!
//! 自适应判据：开机先收 128 块（≈2.56 s）语音域 mono RMS，中位数按 [`VAD_TUNE`] 倍率
//! 整定起音/收尾阈值，标定完成前不落段。阈值随环境底噪走，不依赖单次现场回填的绝对
//! 值；标定过低（无有效拾音）自动重采样。
//!
//! 周期判向：语音态内每 20 块（400 ms）重估 DoA，同档连续 2 次且置信度过门槛才转向——
//! 起音后长时间处于语音态或用户移动位置仍能跟随。半双工：`gated`（播放面 `tts_gate`）
//! 期间整段重置——扬声器回授不进 VAD，也不进云端 ASR。
//! 负载分工：本文件只放运行态与节拍；分段落盘在 [`seg`]、判向策略在 [`doa`]、开机标定在 [`cal`]。

use std::sync::{Arc, Mutex};

use rr_audio_mech::{
    rr3_chan_pick, rr3_chan_take, rr3_frame_rms, Rr3DoaBin, Rr3DoaCfg, Rr3DoaTrack, Rr3NoiseEst,
    Rr3VadConfig, Rr3VadEdge, Rr3VadState, Rr3VadTune, RR3_NOISE_FRAMES,
};

use crate::board::MIC_SR_HZ;
use crate::capture::{chunk_to_pcm_into, frame32_to_pair, Rr3DcBlocker};
use crate::log::rr3_info;
use crate::state::Bus;

mod mode;
pub(super) use mode::Rr3VoiceMode;
use mode::{rr3_bufs, rr3_mode_tag, rr3_pre_blocks, rr3_voice_mode, rr3_voice_mode_log};

/// VAD 节拍参数（阈值是标定前的占位，开机标定后由 [`VAD_TUNE`] 覆盖）。
const VAD_BASE: Rr3VadConfig = Rr3VadConfig {
    rms_start: 450,
    rms_tail: 380,
    silence_tail_ms: 350,
    min_speech_ms: 200,
};
/// 阈值剖面：起音 1.5× 噪声中位、收尾 1.25×；下限保证数字静音也能起音，上限
/// 防高噪环境把阈值推到语音电平之上（[`rr3_vad_tune`] 夹取）。
const VAD_TUNE: Rr3VadTune = Rr3VadTune {
    start_q8: 384,
    tail_q8: 320,
    start_min: 450,
    start_max: 3000,
    tail_min: 380,
};
/// 判向参数（与 Pi 侧同源；基线 = 双麦物理间距）。
const DOA_CFG: Rr3DoaCfg = Rr3DoaCfg {
    sample_rate_hz: MIC_SR_HZ,
    frame_ms: 20,
    mic_baseline_mm: 150,
    window_rms_min: 450,
    bin_threshold_deg: 30,
    // 2026-11-23 真板：站板子左侧判 right、右侧判 left → 两麦通道序反向。
    sign: -1,
};
/// DoA 置信度门槛（Q15 ≈ 0.05）：独立双麦噪声的归一化峰值通常 <0.04，相干语音
/// 即使有混响也高于此线；门槛只压漫反射噪声，不误伤弱语音。实际值随 onset 行
/// 的 `conf=` 现场复核，必要时只动这一个策略量。
const DOA_CONF_MIN: i32 = 1_638;
/// 语音态判向节拍（20 块 = 400 ms）与稳定共识次数。
const DOA_EVAL_BLOCKS: u32 = 20;
const DOA_TRACK_NEED: u8 = 2;
/// 两次转向最小间隔（防抖；同档不重复下发）。
const STEER_GAP_MS: u64 = 1_200;
/// 标定底噪中位下限：低于此值判为无有效拾音，重开标定窗。
const CAL_MIN_MEDIAN: i64 = 60;
/// 采集块节拍（20 ms）与每块采样数（320 帧 × 2 声道 / 单声道）。
const FRAME_MS: u64 = 20;
pub(super) const BLOCK_SAMPLES: usize = (MIC_SR_HZ as usize / 1000) * 20 * 2;
const BLK_MONO: usize = BLOCK_SAMPLES / 2;
/// spool 块长必须与写线程一致（两处常量同源，编译期钉死；仅 cloud 档有 spool）。
#[cfg(feature = "cloud")]
const _: () = assert!(BLK_MONO == crate::spool::RR3_SPOOL_BLK);
/// 预滚窗：VAD 起音至少 200 ms 才发 Onset；内存路径预滚 **600 ms**（30 块）确保
/// "你好洛克"这类唤醒前缀在起音偏晚时仍能进段（2026-11-21 真板：10 块预滚下
/// ASR 曾把"你好洛克，今天天气怎么样"的唤醒前缀整段丢掉）。spool 路径受内部
/// SRAM 约束只留 **200 ms**（10 块 = 起音判定窗本身），多出的前缀余量由云端
/// 容错承担。
pub(super) const PRE_ROLL_MEM: usize = 30;
pub(super) const PRE_ROLL_SPOOL: usize = 10;
/// 单段上限：6 s（给云端 ASR 8 s 预算留上传余量；超长强制收段，不无限攒）。
const MAX_UTTER_MS: usize = 6_000;
pub(super) const MAX_UTTER_SAMPLES: usize = (MIC_SR_HZ as usize / 1000) * MAX_UTTER_MS * 2;
/// spool 路径上限是单声道样本数（6 s × 16 kHz = 96 k 样本）。
const MAX_SEG_MONO: usize = MAX_UTTER_SAMPLES / 2;
/// DoA 落 pan：板内运行态用 raw 行程，三档由 axis_gen 生成的档案中位 raw 值
/// 加减 20° 机械余量派生（左/中/右；不再手写 94/114/134——改档案只重跑生成器）。
const DOA_PAN_MARGIN_DEG: u32 = 20;
const PAN_CENTER_DEG: u32 = crate::servo::RR3_AXIS_PAN.2;
const PAN_LEFT_DEG: u32 = PAN_CENTER_DEG - DOA_PAN_MARGIN_DEG;
const PAN_RIGHT_DEG: u32 = PAN_CENTER_DEG + DOA_PAN_MARGIN_DEG;

/// 语音分段运行态（单线程：mic 采集线程独占）。
pub(crate) struct VoiceRun {
    vad: Rr3VadState,
    /// 当前生效判据（标定后替换；收段/重置用它重建状态机）。
    vad_cfg: Rr3VadConfig,
    /// 当前生效判向参数（`window_rms_min` 随标定后的起音阈值走）。
    doa_cfg: Rr3DoaCfg,
    /// 开机底噪标定窗。
    cal: Rr3NoiseEst,
    calibrated: bool,
    cal_tries: u32,
    /// 上次整定使用的底噪 p90（空闲复标变化判据）。
    cal_p90: i64,
    /// 周期判向的稳定滤波与节拍。
    track: Rr3DoaTrack,
    doa_blocks: u32,
    last_bin: Option<Rr3DoaBin>,
    last_steer_ms: u64,
    dc: Rr3DcBlocker,
    /// 本 read 的 24bit 原始帧（交错 L,R；复用容量）。
    raw: Vec<i32>,
    /// 分片 PCM 输出复用缓冲（热路径零分配）。
    pcm: Vec<u8>,
    /// 未满 20 ms 的 s16 立体声样本（交错）。
    pending: Vec<i16>,
    /// 滚动预滚窗（立体声交错）。
    pre: Vec<i16>,
    /// 当前语音段（内存路径；spool 路径不驻留整段）。
    utter: Vec<i16>,
    mode: Rr3VoiceMode,
    /// 预滚窗块数（内存 30 / spool 10）。
    pre_blocks: usize,
    recording: bool,
    /// spool 路径：起音定声道 / 已写单声道样本数 / 本段是否已开录。
    sel: usize,
    sent: usize,
    seg: bool,
    /// 局域网网关上行态（classic voice-local+playout 档）：本段是否已切网关上送。
    #[cfg(all(feature = "playout", feature = "voice-local", not(feature = "cloud")))]
    gw_stream: bool,
    /// 弃段计数（spool 忙/写失败/入队失败；串口抽样点名）。
    #[cfg(feature = "cloud")]
    dropped: u32,
    /// 诊断窗（500 块 = 10 s）：VAD 域 mono RMS 均值 + 峰值 + 播放门状态。
    blocks: u32,
    rms_acc: u64,
    rms_peak: i64,
    /// 当前语音段能量统计（收段日志用于 VAD 现场调参/验收）。
    seg_rms_sum: u64,
    seg_rms_n: u32,
    seg_rms_peak: i64,
    /// VAD 域 RMS 包络 EMA（削底噪尖峰，避免静音计数被瞬态反复打断）。
    vad_rms_smooth: i64,
    last_gate: bool,
}

mod cal;
mod doa;
mod seg;

fn rr3_norm_blk(mono: &[i16], rms: i64, smooth: i64) -> [i16; BLK_MONO] {
    let mut out = [0i16; BLK_MONO];
    for (i, &s) in mono.iter().enumerate() {
        let v = if rms > 0 {
            (s as i64 * smooth / rms).clamp(i16::MIN as i64, i16::MAX as i64)
        } else {
            0
        };
        out[i] = v as i16;
    }
    out
}

impl VoiceRun {
    pub(crate) fn new() -> Self {
        let mode = rr3_voice_mode();
        rr3_voice_mode_log(mode);
        let mut run = Self::rr3_new_cfg(mode);
        if mode != Rr3VoiceMode::Off {
            run.calibrated = false;
            rr3_info(
                "mic",
                &format!("VAD 自标定：收 {RR3_NOISE_FRAMES} 块底噪（≈2.6s），期间不落段"),
            );
        }
        run
    }

    /// 固定判据构造（单测/无标定路径）；生产走 [`VoiceRun::new`]。
    #[cfg(all(test, feature = "cloud"))]
    fn rr3_new_mode(mode: Rr3VoiceMode) -> Self {
        Self::rr3_new_cfg(mode)
    }

    /// 按承载方式定型（分配策略见 [`crate::psram`]）。
    fn rr3_new_cfg(mode: Rr3VoiceMode) -> Self {
        let pre_blocks = rr3_pre_blocks(mode);
        let (raw, pending, pre, utter) = rr3_bufs(mode, pre_blocks);
        let pcm = if mode == Rr3VoiceMode::Off {
            Vec::new()
        } else {
            Vec::with_capacity(2048)
        };
        crate::mem::rr3_heap_mark("mic-voice", rr3_mode_tag(mode));
        Self {
            vad: Rr3VadState::rr3_vad_new(VAD_BASE, FRAME_MS),
            vad_cfg: VAD_BASE,
            doa_cfg: DOA_CFG,
            cal: Rr3NoiseEst::rr3_new(),
            calibrated: true,
            cal_tries: 0,
            cal_p90: 0,
            track: Rr3DoaTrack::rr3_new(DOA_TRACK_NEED),
            doa_blocks: 0,
            last_bin: None,
            last_steer_ms: 0,
            dc: Rr3DcBlocker::new(),
            raw,
            pcm,
            pending,
            pre,
            utter,
            mode,
            pre_blocks,
            recording: false,
            sel: 0,
            sent: 0,
            seg: false,
            #[cfg(all(feature = "playout", feature = "voice-local", not(feature = "cloud")))]
            gw_stream: false,
            #[cfg(feature = "cloud")]
            dropped: 0,
            blocks: 0,
            rms_acc: 0,
            rms_peak: 0,
            seg_rms_sum: 0,
            seg_rms_n: 0,
            seg_rms_peak: 0,
            vad_rms_smooth: 0,
            last_gate: false,
        }
    }

    /// 一次 I2S read：原始帧 → DC/增益 → 20 ms 块 → VAD/DoA/分段。
    pub(crate) fn batch(&mut self, buf: &[u8], nbytes: usize, bus: &Arc<Mutex<Bus>>, gated: bool) {
        self.last_gate = gated;
        if gated || self.mode == Rr3VoiceMode::Off {
            self.reset();
            return;
        }
        self.raw.clear();
        for f in 0..nbytes / 8 {
            let o = f * 8;
            let (l, r) = frame32_to_pair(&buf[o..o + 8]);
            self.raw.push(l);
            self.raw.push(r);
        }
        chunk_to_pcm_into(
            &self.raw,
            crate::board::MIC_GAIN,
            &mut self.dc,
            &mut self.pcm,
        );
        self.pending.extend(
            self.pcm
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]])),
        );
        while self.pending.len() >= BLOCK_SAMPLES {
            let mut block = [0i16; BLOCK_SAMPLES];
            block.copy_from_slice(&self.pending[..BLOCK_SAMPLES]);
            self.pending.drain(..BLOCK_SAMPLES);
            self.block(&block, bus);
        }
    }

    /// 单块：能量择声道 → 底噪标定或 VAD 边沿 → 语音累积 → 周期判向。
    ///
    /// 每块只做一次能量择声道 + 一次抽取（`rr3_chan_pick/take`，零分配）：
    /// spool 路径起音后固定 `sel`，避免段内声道跳变。
    fn block(&mut self, block: &[i16], bus: &Arc<Mutex<Bus>>) {
        let mut mono = [0i16; BLK_MONO];
        let sel = self.block_sel(block);
        rr3_chan_take(block, 2, sel, &mut mono);
        let rms = self.voice_stats(&mono);
        self.pre_extend(block);
        if !self.calibrated {
            self.vad_rms_smooth = rms.max(0);
            self.cal_tick(rms);
            return;
        }
        if !self.recording {
            self.cal_idle(rms, self.blocks);
        }
        // VAD 域用 EMA 平滑后的 RMS 包络（α=1/4 ≈ 80ms）：低信噪比下底噪尖峰
        // 反复打断静音计数，平滑后静音尾才能稳定攒满；ASR 段仍用原始 mono/block。
        let smooth = (self.vad_rms_smooth * 3 + rms.max(0)) / 4;
        self.vad_rms_smooth = smooth;
        let vad_blk = rr3_norm_blk(&mono, rms, smooth);
        match self.vad.rr3_vad_feed(&vad_blk) {
            Some(Rr3VadEdge::Onset { .. }) => self.onset(bus),
            Some(Rr3VadEdge::Offset { .. }) => self.finish(bus, "offset"),
            None => {
                if self.recording {
                    self.append(bus, &mono, block);
                }
            }
        }
        self.seg_tail(bus, rms);
    }

    fn seg_tail(&mut self, bus: &Arc<Mutex<Bus>>, rms: i64) {
        if !self.recording {
            return;
        }
        self.seg_rms_n = self.seg_rms_n.wrapping_add(1);
        self.seg_rms_sum = self.seg_rms_sum.saturating_add(rms.max(0) as u64);
        self.seg_rms_peak = self.seg_rms_peak.max(rms);
        self.doa_tick(bus);
    }

    /// 本块择声道：spool 段内与网关上行段固定起音声道，其余按块能量择高。
    fn block_sel(&self, block: &[i16]) -> usize {
        #[cfg(all(feature = "playout", feature = "voice-local", not(feature = "cloud")))]
        if self.recording && self.mode == Rr3VoiceMode::Local && self.gw_stream {
            return self.sel;
        }
        if self.recording && self.mode == Rr3VoiceMode::Flash {
            self.sel
        } else {
            rr3_chan_pick(block, 2)
        }
    }

    /// VAD 域诊断窗（500 块 = 10 s 一行）：mono RMS 均值/峰值、播放门与当前
    /// 阈值，供现场判断"底噪多高 / 阈值标到哪 / 麦有没有进 VAD"。
    fn voice_stats(&mut self, mono: &[i16]) -> i64 {
        self.blocks = self.blocks.wrapping_add(1);
        let rms = rr3_frame_rms(mono).max(0);
        self.rms_acc += rms as u64;
        self.rms_peak = self.rms_peak.max(rms);
        if self.blocks % 500 != 0 {
            return rms;
        }
        let avg = self.rms_acc / 500;
        self.rms_acc = 0;
        let peak = std::mem::take(&mut self.rms_peak);
        rr3_info(
            "mic",
            &format!(
                "voice mono_rms={avg} peak={peak} gate={} start={} tail={} blocks={}",
                self.last_gate, self.vad_cfg.rms_start, self.vad_cfg.rms_tail, self.blocks
            ),
        );
        rms
    }

    /// 预滚窗滚动（上限 `pre_blocks` 块）。
    fn pre_extend(&mut self, block: &[i16]) {
        self.pre.extend_from_slice(block);
        let cap = self.pre_blocks * BLOCK_SAMPLES;
        if self.pre.len() > cap {
            let drop = self.pre.len() - cap;
            self.pre.drain(..drop);
        }
    }

    /// 半双工/断流重置：VAD 与缓冲全部清零，回到未起音态；spool 段显式弃掉。
    /// 已完成的底噪标定保留（阈值跟环境走，不因一次播放回退）。
    fn reset(&mut self) {
        if self.seg {
            self.seg = false;
            #[cfg(feature = "cloud")]
            crate::spool::rr3_spool_abort();
        }
        self.sent = 0;
        #[cfg(all(feature = "playout", feature = "voice-local", not(feature = "cloud")))]
        {
            self.gw_stream = false;
        }
        self.track.rr3_reset();
        self.last_bin = None;
        self.doa_blocks = 0;
        if !self.recording && self.pending.is_empty() && self.pre.is_empty() {
            return;
        }
        self.recording = false;
        self.vad = Rr3VadState::rr3_vad_new(self.vad_cfg, FRAME_MS);
        self.vad_rms_smooth = 0;
        self.dc.reset();
        self.raw.clear();
        self.pending.clear();
        self.pre.clear();
        self.utter.clear();
    }
}

#[cfg(all(test, feature = "cloud"))]
mod tests;
