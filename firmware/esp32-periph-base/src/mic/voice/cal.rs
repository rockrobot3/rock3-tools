// SPDX-License-Identifier: Apache-2.0
//! voice 底噪标定策略：开机满窗 + 空闲周期复标 → 阈值剖面 → VAD/DoA 门限同步。

use rr_audio_mech::{rr3_vad_tune, Rr3NoiseEst};

use super::*;
use crate::log::rr3_info;

impl VoiceRun {
    /// 单次阈值整定：p90 兜底 + EMA 包络配合（详见调用处注释）。
    fn tune_cfg(&self, med: i64, p90: i64) -> Rr3VadConfig {
        let base = rr3_vad_tune(med, &VAD_TUNE, VAD_BASE);
        // 2026-12-31 真板实录：底噪与语音仅差 ~1.5dB，逐块硬阈值会被底噪尖峰打断。
        // VAD 前做 RMS 包络 EMA 平滑后：起音取 p90、收尾取 0.95×p90，静音尾 350ms；
        // p90 随环境漂移（实测 484→528）由空闲复标跟随，避免 tail 落到均值以下。
        // 空闲复标若把 start 一路推高（实录 450→706），会高过日常语音持续电平
        // （均值 ~520 / 峰值 ~680）导致唤不醒；故阈值设上限，只允许向下适应更安静环境。
        let start = p90.max(base.rms_start).min(VAD_TUNE.start_max).min(530);
        let tail = ((p90 * 95) / 100)
            .max(base.rms_tail)
            .clamp(VAD_TUNE.tail_min, 490.max(VAD_TUNE.tail_min))
            .min((start - 20).max(VAD_TUNE.tail_min))
            .min(start);
        Rr3VadConfig {
            rms_start: start,
            rms_tail: tail,
            ..base
        }
    }

    /// 标定一拍：未满窗静默累积；满窗后整定并在下一块生效。
    pub(super) fn cal_tick(&mut self, rms: i64) {
        self.cal.rr3_feed(rms);
        if !self.cal.rr3_ready() {
            return;
        }
        let Some(med) = self.cal.rr3_median() else {
            return;
        };
        if med < CAL_MIN_MEDIAN {
            self.rr3_cal_retry(med);
            return;
        }
        let p90 = self.cal.rr3_pct(90).unwrap_or(med);
        let cfg = self.tune_cfg(med, p90);
        self.vad.rr3_vad_retune(cfg);
        self.vad_cfg = cfg;
        self.doa_cfg.window_rms_min = cfg.rms_start;
        self.calibrated = true;
        self.cal_p90 = p90;
        rr3_info("mic", &format!("VAD 标定 median={med} p90={p90} → start={} tail={} silence_tail={}ms min_speech={}ms max_utter={}ms", cfg.rms_start, cfg.rms_tail, cfg.silence_tail_ms, cfg.min_speech_ms, MAX_UTTER_MS));
    }

    /// 空闲底噪跟踪（已标定且不在录音态时每块调用）：持续刷新底噪环，周期性
    /// 复标阈值；p90 变化 <16 不动作，避免阈值抖动。语音态/播放门期间不喂，
    /// 不把话音/回授算进底噪。
    pub(super) fn cal_idle(&mut self, rms: i64, blocks: u32) {
        self.cal.rr3_feed(rms);
        if blocks % (RR3_NOISE_FRAMES as u32) != 0 {
            return;
        }
        let Some(med) = self.cal.rr3_median() else {
            return;
        };
        if med < CAL_MIN_MEDIAN {
            return;
        }
        let p90 = self.cal.rr3_pct(90).unwrap_or(med);
        if (p90 - self.cal_p90).abs() < 16 {
            return;
        }
        let cfg = self.tune_cfg(med, p90);
        self.vad.rr3_vad_retune(cfg);
        self.vad_cfg = cfg;
        self.doa_cfg.window_rms_min = cfg.rms_start;
        self.cal_p90 = p90;
        rr3_info(
            "mic",
            &format!(
                "VAD 空闲复标 median={med} p90={p90} → start={} tail={}",
                cfg.rms_start, cfg.rms_tail
            ),
        );
    }

    /// 底噪中位过低（无有效拾音）：重开标定窗，期间继续不落段并抽样点名。
    fn rr3_cal_retry(&mut self, med: i64) {
        self.cal_tries = self.cal_tries.wrapping_add(1);
        if self.cal_tries <= 3 || self.cal_tries % 10 == 0 {
            rr3_info(
                "mic",
                &format!(
                    "VAD 标定底噪过低 median={med}（第 {} 次重采样；查麦克风/供电）",
                    self.cal_tries
                ),
            );
        }
        self.cal = Rr3NoiseEst::rr3_new();
    }
}
