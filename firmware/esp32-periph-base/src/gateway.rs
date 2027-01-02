// SPDX-License-Identifier: Apache-2.0
//! 局域网语音网关客户端（classic：voice-local + playout 档）：板侧只做
//! 采集/VAD/DoA 上行与回传 PCM 播放/动作执行，ASR/唤醒/LLM/TTS 交由 LAN 网关。
//!
//! 链路：WiFi STA 就绪后由 [`rr3_gw_start`] 起常驻线程，按 NVS 配置连接
//! `ws://host:port/ws`（无 TLS）；断线按 1→2→4→8→10s 退避重连，应用层 5s
//! Ping / 15s 静默判死。上行音频帧走有界队列（[`RR3_GW_UP_CAP`]），网关未就绪
//! 时语音回落本地 VAD 应答闭环（`dialog::rr3_local_wake`）。
//!
//! 观测面：[`rr3_gw_stat_snap`] 出状态/计数，面板 `GET /api/board/gateway` 读回。
//! 凭据（网关 token）只进 NVS，日志与读口均不回显值（token_set 布尔）。

use crate::log::rr3_info;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

mod cfg;
mod link;
mod run;
mod say;
mod voice;

pub(crate) use cfg::{rr3_gw_cfg_get, rr3_gw_cfg_set, rr3_gw_get_json, rr3_gw_parse_body};
pub(crate) use run::rr3_gw_start;
pub(crate) use voice::{rr3_gw_begin, rr3_gw_block, rr3_gw_end};

/// 上行队列深度（帧数）：有线 LAN 下网关线程每轮即刻排空，满则丢最旧并计数。
pub(crate) const RR3_GW_UP_CAP: usize = 16;

/// 应用层帧队列（mic 线程产 → 网关线程按序写 WS 二进制帧）。
static GW_UP: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());
/// 链路健康标记（会话 Ready 置 true，断线/重连/判死置 false）。
pub(crate) static GW_LIVE: AtomicBool = AtomicBool::new(false);
/// 配置代次：面板写入后递增，网关线程据此关闭旧连接重连。
pub(crate) static GW_EPOCH: AtomicU32 = AtomicU32::new(1);
/// 应用层帧序号（AudioUp/UtterEnd 各自独立递增）。
pub(crate) static GW_SEQ_UP: AtomicU32 = AtomicU32::new(0);
pub(crate) static GW_SEQ_END: AtomicU32 = AtomicU32::new(0);
/// 收发/丢弃/轮次计数（热路径无锁自增，观测面快照时一并读回）。
pub(crate) static GW_TX: AtomicU32 = AtomicU32::new(0);
pub(crate) static GW_RX: AtomicU32 = AtomicU32::new(0);
pub(crate) static GW_DROP: AtomicU32 = AtomicU32::new(0);
pub(crate) static GW_TURNS: AtomicU32 = AtomicU32::new(0);

/// 网关链路观测快照（状态、最近错误、收发计数）。
#[derive(Clone)]
pub(crate) struct Rr3GwStat {
    pub(crate) state: &'static str,
    pub(crate) last_err: String,
    pub(crate) tx_frames: u32,
    pub(crate) rx_frames: u32,
    pub(crate) drop_frames: u32,
    pub(crate) turns: u32,
}

struct Rr3GwState {
    state: &'static str,
    last_err: String,
}

static GW_STATE: Mutex<Rr3GwState> = Mutex::new(Rr3GwState {
    state: "idle",
    last_err: String::new(),
});

/// 语音线程门：网关已就绪才走上行流（否则本地闭环兜底）。
pub(crate) fn rr3_gw_live() -> bool {
    GW_LIVE.load(Ordering::Acquire)
}

/// 上行帧入队（满丢最旧并计 `drop_frames`；有界保证不撑爆 SRAM）。
pub(crate) fn rr3_gw_up_push(frame: Vec<u8>) {
    let mut q = GW_UP.lock().unwrap_or_else(|p| p.into_inner());
    if q.len() >= RR3_GW_UP_CAP {
        q.pop_front();
        GW_DROP.fetch_add(1, Ordering::Relaxed);
    }
    q.push_back(frame);
}

pub(crate) fn rr3_gw_up_pop() -> Option<Vec<u8>> {
    GW_UP.lock().unwrap_or_else(|p| p.into_inner()).pop_front()
}

/// 清空上行队列（断线/重连时丢弃陈旧帧并计入丢弃计数）。
pub(crate) fn rr3_gw_up_clear() -> usize {
    let mut q = GW_UP.lock().unwrap_or_else(|p| p.into_inner());
    let n = q.len();
    q.clear();
    GW_DROP.fetch_add(n as u32, Ordering::Relaxed);
    n
}

/// 更新链路状态（状态或错误变化才打一行，断线重试不刷屏）。
pub(crate) fn rr3_gw_state(state: &'static str, err: &str) {
    let mut st = GW_STATE.lock().unwrap_or_else(|p| p.into_inner());
    let changed = (st.state != state) | (st.last_err != err);
    st.state = state;
    st.last_err = err.to_string();
    drop(st);
    if changed {
        let sep = [": ", ""][usize::from(err.is_empty())];
        rr3_info("gw", &format!("链路状态 {state}{sep}{err}"));
    }
}

/// 观测快照（状态/错误锁窗内 Clone，计数无锁读，出锁组 JSON）。
pub(crate) fn rr3_gw_stat_snap() -> Rr3GwStat {
    let st = GW_STATE.lock().unwrap_or_else(|p| p.into_inner());
    Rr3GwStat {
        state: st.state,
        last_err: st.last_err.clone(),
        tx_frames: GW_TX.load(Ordering::Relaxed),
        rx_frames: GW_RX.load(Ordering::Relaxed),
        drop_frames: GW_DROP.load(Ordering::Relaxed),
        turns: GW_TURNS.load(Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_queue_bounded() {
        let _ = rr3_gw_up_clear();
        for i in 0..(RR3_GW_UP_CAP + 4) {
            rr3_gw_up_push(vec![i as u8]);
        }
        let first = rr3_gw_up_pop().unwrap_or_default();
        assert_eq!(first, vec![4]);
        let n = rr3_gw_up_clear();
        assert_eq!(n, RR3_GW_UP_CAP - 1);
    }
}
