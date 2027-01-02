// SPDX-License-Identifier: Apache-2.0
//! 播放线程内部：块搬运/空闲心跳/退出与计数；对外 API 留在父模块。
//!
//! 本文件只服务常驻播放线程（主体循环及其取数/写块/收尾/计账辅助），环状态与
//! 半双工门由父模块 `playout.rs` 持有并对外暴露。

use super::*;
use crate::log::{rr3_info, rr3_warn};
use std::thread;

/// 播放线程主体：I2S1 TX 装配 → 消费环；空转续 `audio-out` 心跳。
pub(super) fn play_run(
    i2s1: impl Peripheral<P = I2S1> + 'static,
    bclk: impl Peripheral<P = impl InputPin + OutputPin> + 'static,
    dout: impl Peripheral<P = impl OutputPin> + 'static,
    ws: impl Peripheral<P = impl InputPin + OutputPin> + 'static,
    state: Arc<Mutex<Rr3PlayState>>,
    bus: Arc<Mutex<Bus>>,
) {
    let cfg = StdConfig::philips(PLAY_RATE_HZ, DataBitWidth::Bits16);
    let Ok(mut tx) =
        I2sDriver::new_std_tx(i2s1, &cfg, bclk, dout, None::<AnyIOPin>, ws).map_err(|e| {
            rr3_warn(
                "spk",
                &format!("I2S1 TX 装配失败: {e:?}（播放面缺席，查功放三线与供电/共地）"),
            )
        })
    else {
        play_dead(&state);
        return;
    };
    if tx.tx_enable().is_err() {
        rr3_warn("spk", "I2S1 tx_enable 失败（播放面缺席）");
        play_dead(&state);
        return;
    }
    rr3_info(
        "spk",
        &format!(
            "播放面起：I2S1 TX {PLAY_RATE_HZ}Hz 16bit stereo ring={PLAY_RING_BYTES}B（W7-b2 流式）"
        ),
    );
    let mut buf = [0u8; PLAY_CHUNK];
    let mut t0: Option<Instant> = None;
    loop {
        let Some(action) = play_take(&state, &mut buf) else {
            return;
        };
        match action {
            Action::Idle { running } => play_idle(&mut tx, running),
            Action::Data(n) => {
                if play_write(&mut tx, &bus, &state, &buf[..n]) {
                    t0.get_or_insert_with(Instant::now);
                } else {
                    t0 = None;
                }
            }
            Action::Done {
                abort,
                want_ms,
                src_bytes,
            } => play_done(&bus, &state, abort, want_ms, src_bytes, &mut t0),
        }
    }
}

/// 空闲拍：续心跳；有流未开播时轻睡，无流时用静音块按 DMA 消费自然节流
/// （写失败退避 5 ms，避免错误路径紧循环）。
fn play_idle(tx: &mut I2sDriver<'static, I2sTx>, running: bool) {
    crate::autonomy::rr3_beat(Rr3Task::AudioOut);
    if running {
        thread::sleep(Duration::from_millis(5));
        return;
    }
    if tx.write_all(&PLAY_SILENCE, PLAY_TIMEOUT).is_err() {
        thread::sleep(Duration::from_millis(5));
    }
}

/// I2S 装配失败：把环标成不可用（阻塞中的生产者据此失败，不无限等）。
fn play_dead(state: &Arc<Mutex<Rr3PlayState>>) {
    if let Ok(mut st) = state.lock() {
        st.alive = false;
    }
}

/// 单拍取数（锁内只做判态/搬块，I2S 写在锁外）；None = 播放线程退出。
fn play_take(state: &Arc<Mutex<Rr3PlayState>>, buf: &mut [u8; PLAY_CHUNK]) -> Option<Action> {
    let Ok(mut st) = state.lock() else {
        return None;
    };
    if !st.running {
        return Some(Action::Idle { running: false });
    }
    if !st.bytes.is_empty() {
        let n = st.bytes.len().min(buf.len());
        for (dst, src) in buf[..n].iter_mut().zip(st.bytes.drain(..n)) {
            *dst = src;
        }
        return Some(Action::Data(n));
    }
    if st.end {
        let action = Action::Done {
            abort: st.abort,
            want_ms: st.want_ms,
            src_bytes: st.src_bytes,
        };
        // 保持 running=true 直到 play_done 记完账再 finish：生产者 claim 必须
        // 等到本条流的 tts_played/tts_fail 落袋后才能开新流，避免计数串账。
        return Some(action);
    }
    Some(Action::Idle { running: true })
}

/// 写一块到 I2S；失败计数并复位本条流，返回 false（不 panic）。
fn play_write(
    tx: &mut I2sDriver<'static, I2sTx>,
    bus: &Arc<Mutex<Bus>>,
    state: &Arc<Mutex<Rr3PlayState>>,
    chunk: &[u8],
) -> bool {
    lock_bus(bus).st.tts_gate = true;
    if tx.write_all(chunk, PLAY_TIMEOUT).is_ok() {
        crate::autonomy::rr3_beat(Rr3Task::AudioOut);
        return true;
    }
    crate::mem::rr3_heap_mark("playout", "fail");
    rr3_warn(
        "spk",
        "I2S 写失败（DMA 不排空？查功放供电/时钟）——中止本条流",
    );
    {
        let mut b = lock_bus(bus);
        b.st.stats.tts_fail = b.st.stats.tts_fail.saturating_add(1);
        b.st.tts_gate = false;
    }
    if let Ok(mut st) = state.lock() {
        st.failed();
    }
    false
}

/// 流结束收尾：清半双工门，按 abort/空流计 fail，否则计 played 并对账时长；
/// 计账完成后才 finish 置 running=false，让下一条流的基线看到已落袋计数。
fn play_done(
    bus: &Arc<Mutex<Bus>>,
    state: &Arc<Mutex<Rr3PlayState>>,
    abort: bool,
    want_ms: u64,
    src_bytes: usize,
    t0: &mut Option<Instant>,
) {
    lock_bus(bus).st.tts_gate = false;
    let elapsed = t0.take().map_or(0, |t| t.elapsed().as_millis() as u64);
    if abort || src_bytes == 0 {
        {
            let mut b = lock_bus(bus);
            b.st.stats.tts_fail = b.st.stats.tts_fail.saturating_add(1);
        }
        crate::mem::rr3_heap_mark("playout", "fail");
        rr3_info(
            "spk",
            &format!(
                "播放{}: src={src_bytes}B 应播={want_ms}ms 实耗={elapsed}ms",
                if abort { "中止" } else { "空流" }
            ),
        );
    } else {
        {
            let mut b = lock_bus(bus);
            b.st.stats.tts_played = b.st.stats.tts_played.saturating_add(1);
        }
        crate::mem::rr3_heap_mark("playout", "done");
        rr3_info(
            "spk",
            &format!(
                "播放完成 pcm={src_bytes}B 应播={want_ms}ms 实耗={elapsed}ms 误差={}%",
                err_pct(want_ms, elapsed)
            ),
        );
    }
    if let Ok(mut st) = state.lock() {
        st.finish();
    }
}

/// 播放线程单拍动作（锁内只做判态/取数，I2S 写在锁外）。
enum Action {
    Idle {
        running: bool,
    },
    Data(usize),
    Done {
        abort: bool,
        want_ms: u64,
        src_bytes: usize,
    },
}

/// 时长误差百分比（整数；`want=0` 回 0，不造伪精度）。
pub(super) fn err_pct(want: u64, got: u64) -> u64 {
    want.abs_diff(got) * 100 / want.max(1) * (want > 0) as u64
}
