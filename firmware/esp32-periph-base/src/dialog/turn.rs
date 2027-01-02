// SPDX-License-Identifier: Apache-2.0
//! 对话整轮编排（N-19；R2-d 接共享运行器核心）：语音段 → 云 ASR → 唤醒门 →
//! 意图/动作 → 云 LLM → 云 TTS → 本板播放 → 核验；编排/重试/预算/deadline/
//! 终态全归 `rr-dialog-runner`，本件只做轮首准入、端口装配与终态打印。

use std::sync::{Arc, Mutex};

use rr_cloud_proto::RR3_CONTRACT_HEAP_WAIT_MS;
use rr_dialog_mech::{Rr3ErrorCode, Rr3TurnState};
use rr_dialog_runner::Rr3TurnCaps;

use super::ports::{rr3_print_record, Rr3EspInput, Rr3EspPorts};
use super::speak::rr3_speak_plain;
use super::stage::rr3_spool_release;
use super::{rr3_beat_dialog, rr3_face, rr3_face_temp};
use crate::log::{rr3_info, rr3_warn};
use crate::state::{lock_bus, now_ms, Bus};

/// 对话轮内部 SRAM 准入预算（S3 余量②）：mbedTLS 只走内部 SRAM（PSRAM 不计）；
/// 准入取 56 KB，短等取契约生成常量；不足即弃轮并点名。
const DIALOG_INT_BUDGET_BYTES: usize = 56 * 1024;
/// 云端失败时的降级播报（契约 §4：不得静默弃轮；TTS 也失败则只留串口点名）。
const RR3_DEGRADE_TEXT: &str = "网络不太通畅，请稍后再试。";

/// 一整轮（内存段）：ASR → 意图执行 → LLM → TTS → 播放等待 → 表情回落。
/// 由 cloud worker 在收 `Rr3CloudJob::Turn` 时调用（线程与 TLS 栈同 TTS）。
pub(crate) fn rr3_turn(bus: &Arc<Mutex<Bus>>, pcm: Vec<i16>) {
    rr3_turn_run(bus, Rr3EspInput::Mem(pcm));
}

/// 一整轮（spool 段，无 PSRAM 路径）：从 flash 分块读并流式 ASR，随后释放记录。
/// 无论识别成败都释放——段已消费，`Done` 拒新段会让后续语音全部丢弃。
pub(crate) fn rr3_turn_spool(bus: &Arc<Mutex<Bus>>, info: rr_audio_mech::Rr3SegInfo) {
    rr3_info(
        "dialog",
        &format!(
            "spool 段 seq={} len={}B crc={:#010x} 上传",
            info.seq, info.len, info.crc32
        ),
    );
    rr3_turn_run(bus, Rr3EspInput::Spool(info));
}

fn rr3_turn_run(bus: &Arc<Mutex<Bus>>, input: Rr3EspInput) {
    let is_spool = matches!(input, Rr3EspInput::Spool(_));
    let Some(t0) = rr3_turn_open(bus) else {
        if is_spool {
            rr3_spool_release();
        }
        return;
    };
    let trace = rr3_next_trace();
    super::speak::rr3_stop_clear(bus);
    let mut ports = Rr3EspPorts::rr3_new(Arc::clone(bus), input);
    let caps = Rr3TurnCaps::full();
    let out = rr_dialog_runner::rr3_run_turn(&mut ports, &caps, &[], trace);
    super::speak::rr3_stop_clear(bus);
    let rec = out.record;
    rr3_print_record(&rec);
    rr3_count_turn(bus, &rec, out.played_ms);
    match rec.state {
        Rr3TurnState::Done => {
            rr3_face_temp(bus, "happy", 2500);
            crate::mem::rr3_heap_mark("dialog", "done");
            rr3_log_done(t0, &ports);
        }
        Rr3TurnState::Cancelled => {
            rr3_face_temp(bus, "surprised", 1500);
            rr3_info(
                "dialog",
                &format!("取消（{}），终止本轮", rec.cancel.map_or("-", |c| c.name())),
            );
        }
        _ => rr3_turn_fail(bus, &ports, rec.error.unwrap_or(Rr3ErrorCode::ParseError)),
    }
}

fn rr3_log_done(t0: u64, ports: &Rr3EspPorts) {
    if ports.is_ack() {
        rr3_info(
            "dialog",
            &format!(
                "唤醒应答 {}ms asr='{}' ack='{}' tts_ms={} pcm={}B",
                now_ms().saturating_sub(t0),
                ports.user_text(),
                ports.reply_text(),
                ports.want_ms(),
                ports.pcm_bytes()
            ),
        );
    } else {
        rr3_info(
            "dialog",
            &format!(
                "轮完成 {}ms asr='{}' reply='{}' actions={} tts_ms={} pcm={}B",
                now_ms().saturating_sub(t0),
                ports.user_text(),
                ports.reply_text(),
                ports.acted(),
                ports.want_ms(),
                ports.pcm_bytes()
            ),
        );
    }
}

/// 对话计数落账（R6-b）：键名与 host `CNT_*` 对齐，供面板/健康聚合通用读取。
fn rr3_count_turn(bus: &Arc<Mutex<Bus>>, rec: &rr_dialog_mech::Rr3TurnRecord, played_ms: u32) {
    let mut b = lock_bus(bus);
    if played_ms > 0 {
        b.st.stats.rounds_audible = b.st.stats.rounds_audible.saturating_add(1);
    }
    match rec.state {
        Rr3TurnState::Done => {
            b.st.stats.rounds_replied = b.st.stats.rounds_replied.saturating_add(1);
        }
        Rr3TurnState::Cancelled => {
            if rec.cancel == Some(rr_dialog_mech::Rr3CancelReason::Deadline) {
                b.st.stats.mech_timeout = b.st.stats.mech_timeout.saturating_add(1);
            } else {
                b.st.stats.mech_cancel = b.st.stats.mech_cancel.saturating_add(1);
            }
        }
        _ => {}
    }
}

/// 失败收尾：点名 + 机制记录已在轮末打印；非静默类失败补一句降级播报。
fn rr3_turn_fail(bus: &Arc<Mutex<Bus>>, ports: &Rr3EspPorts, code: Rr3ErrorCode) {
    rr3_face_temp(bus, super::rr3_fail_face(code), 3000);
    rr3_warn(
        "dialog",
        &format!(
            "轮失败（{}），弃轮: {}",
            code.name(),
            ports.last_err().unwrap_or("-")
        ),
    );
    if matches!(code, Rr3ErrorCode::NoSpeech | Rr3ErrorCode::AsrBad) {
        return;
    }
    let speak = match rr3_speak_plain(bus, RR3_DEGRADE_TEXT) {
        Ok(s) => s,
        Err(c) => format!("tts_fail={}", c.name()),
    };
    rr3_info("dialog", &format!("降级播报 {speak}"));
}

/// 轮首公共段：计时起点、堆账、心跳、内部堆准入、思考表情。
///
/// 返回 `None` = 内部堆预算不足，本轮不进入云链（已点名并回落 idle）——
/// 与"能力缺失显式回错"同一条纪律，不静默降级。
fn rr3_turn_open(bus: &Arc<Mutex<Bus>>) -> Option<u64> {
    let t0 = now_ms();
    if !crate::autonomy::rr3_sntp_synced() {
        rr3_face(bus, "idle");
        rr3_info("dialog", "SNTP 未同步，拒绝云请求（TLS 证书校验依赖墙钟）");
        return None;
    }
    crate::mem::rr3_heap_mark("dialog", "start");
    rr3_beat_dialog();
    let int_free = crate::mem::rr3_int_wait(DIALOG_INT_BUDGET_BYTES, RR3_CONTRACT_HEAP_WAIT_MS);
    if int_free < DIALOG_INT_BUDGET_BYTES {
        rr3_face(bus, "idle");
        rr3_info("dialog", &format!("内部堆预算不足 int_free={int_free}B < {DIALOG_INT_BUDGET_BYTES}B（等待 {RR3_CONTRACT_HEAP_WAIT_MS}ms 后仍不足，弃轮；TLS 前置）"));
        return None;
    }
    rr3_face(bus, "think");
    Some(t0)
}

/// 轮次序号（日志 trace；xtensa 无 64 位原子，用 Mutex）。
fn rr3_next_trace() -> u64 {
    static SEQ: Mutex<u64> = Mutex::new(0);
    let mut s = SEQ.lock().unwrap_or_else(|p| p.into_inner());
    *s = s.saturating_add(1);
    *s
}
