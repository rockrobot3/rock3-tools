// SPDX-License-Identifier: Apache-2.0
//! 采集分片组帧与看门狗（批914 自 `mic.rs` 拆出）：PCM→b64→JSON 事件组帧、
//! 分片就绪落队（背压丢最旧）、诊断位图对账与宿主失联停流。采集线程与统计窗
//! 留父册，本册只做分片面与判据。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use rr_ipc::{
    opcode, rr3_base64_encode, rr3_body_encode, rr3_frame_to_bytes, Rr3Frame, Rr3Header,
    Rr3PayloadType,
};
use serde_json::json;

use crate::audio_gen::RR3_AUDIO_TOPIC;
use crate::board::{
    AUDIO_CHUNK_FRAMES, AUDIO_HOST_TIMEOUT_MS, AUDIO_Q_CAP, MIC_GAIN, MIC_SR_HZ, RR3_HOST_TASK,
    RR3_PERIPH_TASK,
};
use crate::capture::{chunk_to_pcm, push_bounded, Rr3DcBlocker};
use crate::link::rr3_frame_now_ns;
use crate::state::{lock_bus, now_ms, Bus};

use super::{MicStats, MIC_DUMP_READS};
use crate::log::rr3_info;

/// 一分片 → 整帧字节（批D③ Event 帧面，rr-bus `rr3_publish` 板侧等价形）：
/// 采样变换算术（逐通道减**本分片** DC → 24bit 截 16bit → 增益钳位 → s16le 双
/// 通道交错）在 capture 机制件 [`chunk_to_pcm`]（批N23 件三收编，策略量按参）；
/// 本函数只做组帧面——PCM → b64 → JSON 体（seq/format/rate/channels/ms/
/// pcm_b64，形状对齐 rock3-modules/rr3-sense `rr3_pcm_event_body`；topic 键并入体
/// ——rr3_publish 的 `body["topic"]` 同形）→ Event payload → 帧头（SEND /
/// trace_id=0 direct / src=板上 task 2 / dst=宿主 1）→ 整帧字节。
/// 帧构造失败回 None（调用方跳过不 panic 不冒领）。
fn audio_chunk_to_frame(chunk: &[i32], seq: u32, dc: &mut Rr3DcBlocker) -> Option<Vec<u8>> {
    let frames = chunk.len() / 2;
    if frames == 0 {
        return None;
    }
    let pcm = chunk_to_pcm(chunk, MIC_GAIN, dc);
    let body = json!({
        "topic": RR3_AUDIO_TOPIC,
        "seq": seq,
        "format": "s16le",
        "rate": MIC_SR_HZ,
        "channels": 2,
        "ms": AUDIO_CHUNK_FRAMES * 1000 / MIC_SR_HZ as usize,
        "pcm_b64": rr3_base64_encode(&pcm),
    });
    let payload = rr3_body_encode(Rr3PayloadType::Event, body.to_string().as_bytes());
    let mut hdr = Rr3Header::rr3_hdr_broadcast(opcode::SEND, payload.len() as u32);
    hdr.trace_id = 0; // direct 上行（无请求回路）
    hdr.timestamp_ns = rr3_frame_now_ns();
    hdr.src_task = RR3_PERIPH_TASK;
    hdr.dst_task = RR3_HOST_TASK;
    rr3_frame_to_bytes(&Rr3Frame {
        header: hdr,
        payload,
    })
    .ok()
}

/// 诊断位图对账：每 ~[`MIC_DUMP_READS`] 读比一次前 16B 原始位图——**只有与上
/// 一窗完全相同才打印**（正常采集字节窗逐窗都在变 → 静默）。逐窗恒等（0x00E0FF00
/// 一类固定模式）= SD 三态残留（硬件断/虚接）或驱动停摆，此时每 6.4s 一行告警即够。
///
/// 首个采样窗只播种不比较：`last_dump` 初值是全 0，而暖机期首窗也可能全 0，
/// 直接比较会在每次启动误报"停摆"（2026-11-25 classic 真板实证）。播种推迟
/// 一个诊断窗（≈6.4s）；真停摆从第二窗起仍逐窗告警，判据不放宽。
pub(super) fn dump_watch(
    buf: &[u8],
    n: usize,
    last_dump: &mut [u8; 16],
    seen: &mut bool,
    dump_count: u32,
) {
    if dump_count % MIC_DUMP_READS != 1 {
        return;
    }
    let w = 16.min(n);
    let now = &buf[..w];
    if *seen && now == &last_dump[..w] {
        let hex: String = now
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        rr3_info("mic", &format!("dump 逐窗不变（疑似 SD 虚接/停摆） {hex}"));
    }
    last_dump[..w].copy_from_slice(now);
    *seen = true;
}

/// A9.3 宿主失联看门狗：见过心跳（host_ms != 0）才启用（旧宿主无 PING，混版
/// 部署保持常流语义），超窗即自动停流并清空待发队列——宿主进程被杀/整机断电
/// 后，板侧不再对着无人 UART 无穷推流。宿主回来重连即重新握手起流。
pub(super) fn host_watchdog(bus: &Arc<Mutex<Bus>>, audio_on: bool, host_ms: u64) -> bool {
    if audio_on && host_ms != 0 && now_ms().saturating_sub(host_ms) > AUDIO_HOST_TIMEOUT_MS {
        let mut b = lock_bus(bus);
        b.st.audio_on = false;
        b.audio_q.clear();
        rr3_info(
            "mic",
            &format!("宿主心跳停发超 {AUDIO_HOST_TIMEOUT_MS}ms → 自动停流（空行心跳看门狗）"),
        );
        false
    } else {
        audio_on
    }
}

/// 分片就绪段：取 seq（wrapping 自增）→ 组帧（脱锁，b64+JSON ~几 ms）→ 有界
/// 入队（满丢**最旧** + 计 audio_dropped——背压观测面，与 recorder 端 seq 断档
/// 互为对账）。锁只护取号/入队两小段。
pub(super) fn chunk_flush(
    chunk: &mut Vec<i32>,
    dc: &mut Rr3DcBlocker,
    bus: &Arc<Mutex<Bus>>,
    stats: &mut MicStats,
) {
    let seq = {
        let mut b = lock_bus(bus);
        let s = b.st.audio_seq;
        b.st.audio_seq = b.st.audio_seq.wrapping_add(1);
        s
    };
    let t_build = Instant::now();
    let frame = audio_chunk_to_frame(chunk, seq, dc);
    stats.add_build(t_build.elapsed().as_micros() as u64);
    if let Some(bytes) = frame {
        let mut b = lock_bus(bus);
        // 背压入队（capture 机制件）：满丢**最旧**，true = 发生丢弃 → 计观测计数
        if push_bounded(&mut b.audio_q, bytes, AUDIO_Q_CAP) {
            b.st.audio_dropped += 1;
        }
    }
    chunk.clear();
}
