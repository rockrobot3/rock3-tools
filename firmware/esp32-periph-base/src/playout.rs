// SPDX-License-Identifier: Apache-2.0
//! I2S1 TX 真实 PCM 播放面：源 PCM 边收边整形成立体声块，写入 16 KB 有界环，播放线程
//! 按 4 KB 块写 I2S——不聚合整段 PCM Vec，也没有"2 条全量 PCM"的播放队列。
//!
//! 与 `speaker.rs`（验收提示音）互斥：两者都独占 I2S1，同开在编译期报错。只在
//! `--features tts` 编译；默认外设底座固件零行为变化。
//!
//! 半双工：流开始即置 `st.tts_gate`，播完/中止清位（播放线程单点管理，含错误路径）。
//! 退出语义：生产者按环空位阻塞（TCP 背压），播放线程死亡时 `alive=false` 让生产者
//! 立刻失败，不无限等待。
//! 心跳：播放线程空转每 1 s、播放中每写完一块续 `audio-out`；卡在 I2S 写里＝DMA 不
//! 排空，由自治监督壳判死。
//! 采样率固定 16 kHz（与采集链、云 TTS `sample_rate=16000` 同源）；回包率不符显式
//! 失败，不在板侧重采样。WAV/裸 PCM 的容器识别与全局淡入淡出走
//! [`rr_audio_mech::Rr3PcmStream`]（与整段整形逐位同源）。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread as std_thread;
use std::time::{Duration, Instant};

use esp_idf_hal::gpio::{AnyIOPin, InputPin, OutputPin};
use esp_idf_hal::i2s::config::{DataBitWidth, StdConfig};
use esp_idf_hal::i2s::{I2sDriver, I2sTx, I2S1};
use esp_idf_hal::peripheral::Peripheral;
use esp_idf_sys::TickType_t;
#[cfg(feature = "cloud")]
use rr_audio_mech::{rr3_pcm_ms, rr3_wav_pcm, Rr3PcmStream};
use rr_autonomy::Rr3Task;

use crate::log::rr3_info;
use crate::state::{lock_bus, Bus};

#[cfg(feature = "spk-tone")]
compile_error!("tts 与 spk-tone 互斥：两者都独占 I2S1（分开烧录/验收）");

// 播放线程内部（块搬运/空闲心跳/退出与计数）独立子模块；对外 API 留在本文件。
mod thread;

#[cfg(test)]
use thread::err_pct;
use thread::play_run;

/// 播放采样率（云 TTS 请求值与采集链同源）。
const PLAY_RATE_HZ: u32 = 16_000;
/// 首尾淡化帧数（10 ms @16k，消功放上/下电爆音）。
pub(crate) const PLAY_FADE_FRAMES: usize = 160;
/// 环容量（矩阵分项投影；立体声 s16le 字节，16 KB = 128 ms @16k 双声道）。
const PLAY_RING_BYTES: usize = crate::res_gen::RR3_BUF_PLAY_RING;
/// 播放线程单次 I2S 写块（4 KB = 64 ms @16k 双声道；栈上）。
const PLAY_CHUNK: usize = 4_096;
/// 生产者源分块（喂 `Rr3PcmStream` 的粒度；4 KB 栈上）。
#[cfg(feature = "cloud")]
const PLAY_SRC_CHUNK: usize = 4_096;
/// 等待上一条流播完的上限（`/say` 连发时串行化，不丢也不叠播）。
const PLAY_BUSY_MS: u64 = 30_000;
/// 播放线程栈（矩阵分项投影）。
const PLAY_STACK: usize = crate::res_gen::RR3_ST_PLAYOUT;
/// I2S 写阻塞上限（portMAX_DELAY 同义）。
const PLAY_TIMEOUT: TickType_t = u32::MAX;
/// 空闲喂养源：全零帧 = 物理静音（PCM 中点）。W7 现场根修：流结束后 TX
/// 不停止时 DMA 空转会反复放大残留数据（真板实录：对话结束喇叭持续响）。
const PLAY_SILENCE: [u8; PLAY_CHUNK] = [0u8; PLAY_CHUNK];

/// 播放环状态（生产者与播放线程共享；锁只护短临界区，不跨 I2S 写）。
struct Rr3PlayState {
    /// 立体声 s16le 待播字节（≤ [`PLAY_RING_BYTES`]）。
    bytes: VecDeque<u8>,
    /// 生产者已声明流结束。
    end: bool,
    /// 生产者中止（不记 `tts_played`，记 `tts_fail`）。
    abort: bool,
    /// 本条流应播时长（ms；对账用）。
    want_ms: u64,
    /// 本条流源字节数（点名用，不参与整形成本）。
    src_bytes: usize,
    /// 是否有一条流在收/播。
    running: bool,
    /// 播放线程是否存活（I2S 装配失败 = false，生产者立即失败）。
    alive: bool,
}

impl Rr3PlayState {
    fn new() -> Self {
        Self {
            bytes: VecDeque::with_capacity(PLAY_RING_BYTES),
            end: false,
            abort: false,
            want_ms: 0,
            src_bytes: 0,
            running: false,
            alive: false,
        }
    }

    /// 收尾/中止共用：清空并回到空闲态。
    fn finish(&mut self) {
        self.bytes.clear();
        self.end = false;
        self.abort = false;
        self.want_ms = 0;
        self.src_bytes = 0;
        self.running = false;
    }

    /// 写失败后的终止态：置 abort/end 让仍在喂数据的生产者立刻拿到错误退出
    /// （否则它会继续入环，16 KB 满后永久阻塞——播放线程此时只回 Idle，不再消费）；
    /// `running = false` 让播放线程停在 Idle，不再走 Done 把同一次失败重复计账。
    fn failed(&mut self) {
        self.bytes.clear();
        self.abort = true;
        self.end = true;
        self.running = false;
    }
}

/// 播放环槽（未装配 = None；克隆 Arc 后立即放锁）。
static PLAY_SLOT: Mutex<Option<Arc<Mutex<Rr3PlayState>>>> = Mutex::new(None);

/// 起常驻播放线程（I2S1 引脚由调用方按芯片档传入）。
pub(crate) fn spawn_player(
    i2s1: impl Peripheral<P = I2S1> + Send + 'static,
    bclk: impl Peripheral<P = impl InputPin + OutputPin> + Send + 'static,
    dout: impl Peripheral<P = impl OutputPin> + Send + 'static,
    ws: impl Peripheral<P = impl InputPin + OutputPin> + Send + 'static,
    bus: Arc<Mutex<Bus>>,
) {
    let state = Arc::new(Mutex::new(Rr3PlayState::new()));
    // 环在 spawn 时即可收（早期 /say 不撞"未存活"窗）；I2S 装配失败时线程翻回
    // false，阻塞在 feed 里的生产者随即失败，不会无限等。
    let _ = state.lock().map(|mut st| st.alive = true);
    let _ = PLAY_SLOT.lock().map(|mut slot| *slot = Some(state.clone()));
    // 起栈前等连续块：启动期 httpd/WiFi 线程与音频面并发，16KB 栈偶发被碎片
    // 卡住（真板实测最大连续块 15,360B < 16,384B，总空闲却有 32KB）。等线程
    // 退出合并大块，最多 2s；超时仍尝试，失败由 spawn 点名。
    let need = PLAY_STACK + 4_096;
    let largest = crate::mem::rr3_heap_wait(need, 2_000);
    if largest < need {
        rr3_info(
            "spk",
            &format!("起栈前连续堆不足 largest={largest}B < {need}B，仍尝试"),
        );
    }
    let spawned = std_thread::Builder::new()
        .name("spk-play".into())
        .stack_size(PLAY_STACK)
        .spawn(move || play_run(i2s1, bclk, dout, ws, state, bus));
    if let Err(e) = spawned {
        crate::degrade::rr3_mark("playout", format!("起播放线程失败: {e:?}"));
        if let Ok(st) = PLAY_SLOT.lock() {
            if let Some(state) = st.as_ref() {
                if let Ok(mut s) = state.lock() {
                    s.alive = false;
                }
            }
        }
    }
}

/// 取环句柄（未装配/锁中毒都如实回错）。
fn play_state() -> Result<Arc<Mutex<Rr3PlayState>>, &'static str> {
    let slot = PLAY_SLOT.lock().map_err(|_| "播放面锁中毒")?;
    slot.clone().ok_or("播放面未装配")
}

/// 开一条流：等上一条播完（有界），复位环并置 running。生产者随后 feed/end。
pub(crate) fn rr3_play_begin() -> Result<(), &'static str> {
    let state = play_state()?;
    rr3_play_claim(&state, PLAY_BUSY_MS)
}

/// 等待上一条流播完并完成计账（有界）：调用方在取播放计数基线前先归零到空闲态。
#[cfg(feature = "cloud")]
pub(crate) fn rr3_play_wait_idle() -> Result<(), &'static str> {
    let state = play_state()?;
    let t0 = Instant::now();
    loop {
        let busy = { state.lock().map_err(|_| "播放面锁中毒")?.running };
        if !busy {
            return Ok(());
        }
        if t0.elapsed().as_millis() as u64 > PLAY_BUSY_MS {
            return Err("播放面忙（上一条流未播完）");
        }
        std_thread::sleep(Duration::from_millis(10));
    }
}

/// 等位并占用播放环：忙超时只回错，绝不改写上一条流（abort/清环由调用方在
/// 已成功开流后的失败路径才做）。
fn rr3_play_claim(state: &Mutex<Rr3PlayState>, wait_ms: u64) -> Result<(), &'static str> {
    let t0 = Instant::now();
    loop {
        {
            let mut st = state.lock().map_err(|_| "播放面锁中毒")?;
            if !st.alive {
                return Err("播放线程未存活");
            }
            if !st.running {
                st.finish();
                st.running = true;
                return Ok(());
            }
        }
        if t0.elapsed().as_millis() as u64 > wait_ms {
            return Err("播放面忙（上一条流未播完）");
        }
        std_thread::sleep(Duration::from_millis(10));
    }
}

fn rr3_ring_push(state: &Arc<Mutex<Rr3PlayState>>, data: &[u8]) -> Result<usize, &'static str> {
    let mut st = state.lock().map_err(|_| "播放面锁中毒")?;
    if !st.alive {
        return Err("播放线程已退出");
    }
    if st.abort {
        return Err("播放已中止");
    }
    let room = PLAY_RING_BYTES.saturating_sub(st.bytes.len());
    let n = room.min(data.len());
    st.bytes.extend(data[..n].iter().copied());
    Ok(n)
}

/// 生产者塞一块**已成形的立体声**字节：环满时阻塞（播放线程按 32 KB/s 消费）。
pub(crate) fn rr3_play_feed(data: &[u8]) -> Result<(), &'static str> {
    let state = play_state()?;
    let mut data = data;
    while !data.is_empty() {
        let n = rr3_ring_push(&state, data)?;
        if n == 0 {
            std_thread::sleep(Duration::from_millis(2));
            continue;
        }
        data = &data[n..];
    }
    Ok(())
}

/// 声明流结束：播放线程排空环后计 `tts_played` 并清门。
pub(crate) fn rr3_play_end(want_ms: u64, src_bytes: usize) -> Result<(), &'static str> {
    let state = play_state()?;
    let mut st = state.lock().map_err(|_| "播放面锁中毒")?;
    st.end = true;
    st.want_ms = want_ms;
    st.src_bytes = src_bytes;
    Ok(())
}

/// 中止当前流：清环、置 abort；播放线程计 `tts_fail`，不冒充播完。
pub(crate) fn rr3_play_abort() {
    let Ok(state) = play_state() else {
        return;
    };
    let Ok(mut st) = state.lock() else {
        return;
    };
    st.abort = true;
    st.end = true;
    st.bytes.clear();
}

/// 整段 PCM（WAV/裸 16k）→ 流式环：`/api/board/play` 与云端 `Play` 作业共用。
///
/// 源 Vec 由云 worker 持有（HTTP 已收全的短消息路径）；播放本身走 16 KB 环，
/// 不再把整段拷进播放队列。失败路径中止并点名，不残留半条流。
#[cfg(feature = "cloud")]
pub(crate) fn rr3_play_stream(src: &[u8]) -> Result<(), &'static str> {
    crate::mem::rr3_heap_mark("playout", "start");
    let rc = rr3_play_feed_all(src);
    if rc.is_err() {
        crate::mem::rr3_heap_mark("playout", "fail");
    }
    rc
}

/// 整段源字节的流式整形（WAV 头剥离、声道/采样率门、全局淡入淡出）。
#[cfg(feature = "cloud")]
fn rr3_play_feed_all(src: &[u8]) -> Result<(), &'static str> {
    let (channels, data) = rr3_play_fmt(src)?;
    if data.is_empty() {
        return Err("PCM 为空");
    }
    rr3_feed_pcm(data, channels)
}

/// 容器/格式门：WAV 校验采样率，裸流按 16k 单声道。
#[cfg(feature = "cloud")]
fn rr3_play_fmt(src: &[u8]) -> Result<(u16, &[u8]), &'static str> {
    let wav = rr3_wav_pcm(src).map_err(|_| "WAV 容器不合法（缺 fmt/data 或非 16bit PCM）")?;
    let Some(w) = wav else {
        return Ok((1, src));
    };
    if w.sample_rate != PLAY_RATE_HZ {
        return Err("采样率非 16 kHz（板侧不重采样，请云侧按 16000 请求）");
    }
    Ok((w.channels, w.data))
}

/// 逐块整形喂环（不含开流/收尾；错误由 [`rr3_feed_pcm`] 统一中止本条流）。
#[cfg(feature = "cloud")]
fn rr3_feed_chunks(
    data: &[u8],
    stream: &mut Rr3PcmStream,
    out: &mut Vec<u8>,
) -> Result<(), &'static str> {
    for chunk in data.chunks(PLAY_SRC_CHUNK) {
        out.clear();
        stream.rr3_feed(chunk, out)?;
        rr3_play_feed(out)?;
    }
    Ok(())
}

/// 源载荷 → 整形 → 播放环 → end（单条流的完整喂入）。开流失败（忙/未存活）只回错
/// 不动上一条流；开流成功后的任何失败才中止本条流，不残留半条流。
#[cfg(feature = "cloud")]
fn rr3_feed_pcm(data: &[u8], channels: u16) -> Result<(), &'static str> {
    let want_ms = rr3_pcm_ms(data.len(), channels, PLAY_RATE_HZ);
    let mut stream = Rr3PcmStream::rr3_new(channels, Some(data.len()), PLAY_FADE_FRAMES)?;
    let mut out = Vec::with_capacity(PLAY_SRC_CHUNK * 2);
    rr3_play_begin()?;
    let rc = rr3_feed_chunks(data, &mut stream, &mut out)
        .and_then(|()| stream.rr3_finish())
        .and_then(|()| rr3_play_end(want_ms, data.len()));
    if rc.is_err() {
        rr3_play_abort();
    }
    rc
}

#[cfg(test)]
mod tests;
