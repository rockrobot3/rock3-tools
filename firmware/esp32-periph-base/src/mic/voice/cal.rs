// SPDX-License-Identifier: Apache-2.0
//! voice 开机底噪标定策略：满窗中位数 → 阈值剖面 → VAD/DoA 门限同步。

use rr_audio_mech::{rr3_vad_tune, Rr3NoiseEst};

use super::*;

impl VoiceRun {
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
        let base_cfg = rr3_vad_tune(med, &VAD_TUNE, VAD_BASE);
        // 2026-12-31 真板实录（三轮现场回归）：房间底噪与语音电平仅差 ~1.5dB
        // （底噪均值 430 / p90 522，语音均值 ~520 / 峰值 671），逐块硬阈值必死：
        // ① tail=1.25×median(380) 远低于底噪 p90 → 永远收不了段，每段录满 6s；
        // ② tail=0.9×p90(453)/1.0×p90(522) 仍被底噪尖峰频繁清零静音计数；
        // ③ start=1.15×p90(607) 高于语音持续电平 → 直接唤不醒。
        // 收敛：VAD 前对慢变 RMS 包络做 EMA 平滑（削尖峰，见 voice.rs block），
        // 收尾取 0.95×p90，起音取 1.05×p90；静音尾 350ms 容忍 200ms 句中停顿。
        let start = ((p90 * 105) / 100)
            .max(base_cfg.rms_start)
            .min(VAD_TUNE.start_max);
        let tail = ((p90 * 95) / 100)
            .max(base_cfg.rms_tail)
            .max(VAD_TUNE.tail_min)
            .min((start - 20).max(VAD_TUNE.tail_min))
            .min(start);
        let cfg = Rr3VadConfig {
            rms_start: start,
            rms_tail: tail,
            ..base_cfg
        };
        self.vad.rr3_vad_retune(cfg);
        self.vad_cfg = cfg;
        self.doa_cfg.window_rms_min = cfg.rms_start;
        self.calibrated = true;
        println!(
            "[mic] VAD 标定 median={med} p90={p90} → start={} tail={} silence_tail={}ms min_speech={}ms max_utter={}ms",
            cfg.rms_start, cfg.rms_tail, cfg.silence_tail_ms, cfg.min_speech_ms, MAX_UTTER_MS
        );
    }

    /// 底噪中位过低（无有效拾音）：重开标定窗，期间继续不落段并抽样点名。
    fn rr3_cal_retry(&mut self, med: i64) {
        self.cal_tries = self.cal_tries.wrapping_add(1);
        if self.cal_tries <= 3 || self.cal_tries % 10 == 0 {
            println!(
                "[mic] VAD 标定底噪过低 median={med}（第 {} 次重采样；查麦克风/供电）",
                self.cal_tries
            );
        }
        self.cal = Rr3NoiseEst::rr3_new();
    }
}
