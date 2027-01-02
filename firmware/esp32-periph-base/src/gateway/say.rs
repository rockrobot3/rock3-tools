// SPDX-License-Identifier: Apache-2.0
//! 网关回传 PCM（16 kHz 单声道 s16le）流式播放面：每帧 AudioDown 经
//! [`Rr3PcmStream`] 整形为立体声块喂 I2S1 播放环，TurnEnd 收尾对账时长，
//! 断线/错误显式中止；开流前抢占上一条流（新应答优先，不叠播）。

use std::sync::{Arc, Mutex};

use rr_audio_mech::{rr3_pcm_ms, Rr3PcmStream};

use crate::log::{rr3_info, rr3_warn};
use crate::state::Bus;

/// 网关回传采样率（协议约定 16 kHz 单声道，板侧不重采样）。
const RR3_GW_RATE: u32 = 16_000;

/// 单条回传流的整形状态（网关线程独占）。
#[derive(Default)]
pub(super) struct Rr3GwSay {
    stream: Option<Rr3PcmStream>,
    out: Vec<u8>,
    bytes: usize,
}

impl Rr3GwSay {
    /// 喂一帧单声道 PCM（首帧自动开流；失败记一行并中止本条流）。
    pub(super) fn rr3_push(&mut self, bus: &Arc<Mutex<Bus>>, pcm: &[u8]) {
        if self.stream.is_none() {
            self.rr3_open(bus);
        }
        let Some(st) = self.stream.as_mut() else {
            return;
        };
        self.out.clear();
        let rc = st
            .rr3_feed(pcm, &mut self.out)
            .and_then(|_| crate::playout::rr3_play_feed(&self.out));
        if let Err(e) = rc {
            rr3_warn("gw", &format!("回传播放失败: {e}（中止本条流）"));
            self.rr3_abort();
            return;
        }
        self.bytes += pcm.len();
    }

    fn rr3_open(&mut self, bus: &Arc<Mutex<Bus>>) {
        crate::playout::rr3_play_abort();
        if let Err(e) = crate::playout::rr3_play_begin() {
            rr3_warn("gw", &format!("回传播放开流失败: {e}"));
            return;
        }
        let Ok(st) = Rr3PcmStream::rr3_new(1, None, crate::playout::PLAY_FADE_FRAMES) else {
            rr3_warn("gw", "回传整形器构造失败");
            crate::playout::rr3_play_abort();
            return;
        };
        self.stream = Some(st);
        self.bytes = 0;
        self.out.clear();
        crate::state::rr3_expr_set(bus, "talk");
        rr3_info("gw", "回传语音开播（16kHz mono → I2S1）");
    }

    /// 收尾（TurnEnd）：整帧校验 → 声明流结束（播放线程排空并计账）。
    pub(super) fn rr3_finish(&mut self) {
        let Some(st) = self.stream.take() else {
            return;
        };
        let ms = rr3_pcm_ms(self.bytes, 1, RR3_GW_RATE);
        let rc = st
            .rr3_finish()
            .and_then(|()| crate::playout::rr3_play_end(ms, self.bytes));
        if let Err(e) = rc {
            rr3_warn("gw", &format!("回传收尾失败: {e}（中止）"));
            crate::playout::rr3_play_abort();
        }
        self.bytes = 0;
    }

    /// 断线/错误：中止当前回传流并清状态。
    pub(super) fn rr3_abort(&mut self) {
        if self.stream.take().is_some() {
            crate::playout::rr3_play_abort();
        }
        self.bytes = 0;
        self.out.clear();
    }
}
