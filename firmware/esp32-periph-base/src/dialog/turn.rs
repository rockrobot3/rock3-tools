// SPDX-License-Identifier: Apache-2.0
//! 对话整轮编排（N-19）：语音段 → 云 ASR → 唤醒门 → 意图 → 云 LLM → 云 TTS →
//! 本板播放 → 表情回落；机制控制面全程消费闸门/事件结果，失败路径统一 `on_fail`
//! 落 Failed，轮末输出与 host 同字段的机制记录。
//!
//! 意图：[`rr_intent_mech`] 产出结构化动作；S3 单板只有 servo 执行面（relay 动作如实
//! 点名跳过），舵机作业走运行面 `Job::Move`。心跳：轮内每步续 `dialog`，播放等待按
//! `tts_played/tts_fail` 计数收敛；凭据零回显（配置只经 `rr3_dialog_cfg` 读 NVS）。

use std::sync::{Arc, LazyLock, Mutex};

use rr_cloud_proto::{Rr3TransportError, RR3_CONTRACT_HEAP_WAIT_MS, RR3_CONTRACT_REPLY_MAX_BYTES};
use rr_dialog_mech::{Rr3ErrorCode, Rr3TurnEvent};
use rr_intent_mech::wake::{rr3_wake_decide, Rr3WakeAction, Rr3WakeCfg};

use super::mech::{rr3_mech_code, Rr3EspMech};
use super::speak::{rr3_speak_stage, Rr3SpeakFail};
use super::stage::{
    rr3_apply_actions, rr3_asr_spool, rr3_asr_stage, rr3_llm_stage, rr3_spool_gate,
    rr3_spool_release,
};
use super::{rr3_beat_dialog, rr3_cap_text, rr3_face};
use crate::state::{now_ms, Bus};

/// 对话轮内部 SRAM 准入预算（S3 余量②）：mbedTLS 只走内部 SRAM（PSRAM 不计）；
/// 准入取 56 KB，短等取契约生成常量；不足即弃轮并点名。
const DIALOG_INT_BUDGET_BYTES: usize = 56 * 1024;
/// 云端失败时的降级播报（契约 §4：不得静默弃轮；TTS 也失败则只留串口点名）。
const RR3_DEGRADE_TEXT: &str = "网络不太通畅，请稍后再试。";
/// S3 唤醒配置：与 classic `rock3-modules/rr3-brain/config.toml` 的 `[rr3-brain.wake]`
/// 同值（enable=true、短语表、ack、30s 跟进窗）。云端 ASR 对"洛克"不稳定，
/// 机制核保留"你好"兜底；未命中且窗外 → 静默（不 LLM、不 TTS）。
static S3_WAKE_CFG: LazyLock<Rr3WakeCfg> = LazyLock::new(|| Rr3WakeCfg {
    enable: true,
    phrases: vec!["你好洛克".to_string(), "你好老师".to_string()],
    ack: "我在呢，有什么可以帮您？".to_string(),
    followup_ms: 30_000,
});
/// 最近一次唤醒命中时刻（ms；`None` = 从未唤醒）。cloud worker 单线程调用；
/// xtensa 无 64 位原子，故用 `Mutex` 而非 `AtomicU64`。
static LAST_WAKE_MS: Mutex<Option<u64>> = Mutex::new(None);

/// 一整轮（内存段）：ASR → 意图执行 → LLM → TTS → 播放等待 → 表情回落。
/// 由 cloud worker 在收 `Rr3CloudJob::Turn` 时调用（线程与 TLS 栈同 TTS）。
pub(crate) fn rr3_turn(bus: &Arc<Mutex<Bus>>, pcm: Vec<i16>) {
    let Some(t0) = rr3_turn_open(bus) else {
        return;
    };
    let mut mech = Rr3EspMech::rr3_open(t0);
    let asr = rr3_asr_stage(&pcm);
    rr3_turn_text(bus, t0, asr, &mut mech);
}

/// 一整轮（spool 段，无 PSRAM 路径）：从 flash 分块读并流式 ASR，随后释放记录。
/// 无论识别成败都释放——段已消费，`Done` 拒新段会让后续语音全部丢弃。
pub(crate) fn rr3_turn_spool(bus: &Arc<Mutex<Bus>>, info: rr_audio_mech::Rr3SegInfo) {
    let Some(t0) = rr3_turn_open(bus) else {
        rr3_spool_release();
        return;
    };
    let mut mech = Rr3EspMech::rr3_open(t0);
    println!(
        "[dialog] spool 段 seq={} len={}B crc={:#010x} 上传",
        info.seq, info.len, info.crc32
    );
    if let Err(why) = rr3_spool_gate() {
        mech.rr3_fail(Rr3ErrorCode::AsrBad, now_ms());
        rr3_print_mech(&mech, now_ms());
        rr3_spool_release();
        return rr3_turn_end(bus, &why);
    }
    let asr = rr3_asr_spool(info);
    rr3_spool_release();
    rr3_turn_text(bus, t0, asr, &mut mech);
}

/// 轮首公共段：计时起点、堆账、心跳、内部堆准入、思考表情。
///
/// 返回 `None` = 内部堆预算不足，本轮不进入云链（已点名并回落 idle）——
/// 与"能力缺失显式回错"同一条纪律，不静默降级。
fn rr3_turn_open(bus: &Arc<Mutex<Bus>>) -> Option<u64> {
    let t0 = now_ms();
    if !crate::autonomy::rr3_sntp_synced() {
        rr3_turn_end(bus, "SNTP 未同步，拒绝云请求（TLS 证书校验依赖墙钟）");
        return None;
    }
    crate::mem::rr3_heap_mark("dialog", "start");
    rr3_beat_dialog();
    let int_free = crate::mem::rr3_int_wait(DIALOG_INT_BUDGET_BYTES, RR3_CONTRACT_HEAP_WAIT_MS);
    if int_free < DIALOG_INT_BUDGET_BYTES {
        rr3_turn_end(
            bus,
            &format!(
                "内部堆预算不足 int_free={int_free}B < {DIALOG_INT_BUDGET_BYTES}B（等待 {RR3_CONTRACT_HEAP_WAIT_MS}ms 后仍不足，弃轮；TLS 前置）"
            ),
        );
        return None;
    }
    rr3_face(bus, "think");
    Some(t0)
}

/// ASR 之后的共用链（识别文本 → 唤醒门 → 意图 → LLM → TTS）。
fn rr3_turn_text(
    bus: &Arc<Mutex<Bus>>,
    t0: u64,
    asr: Result<String, Rr3TransportError>,
    mech: &mut Rr3EspMech,
) {
    let Some(text) = rr3_turn_asr(bus, asr, mech) else {
        return;
    };
    let Some(text) = rr3_wake_gate(bus, &text, mech) else {
        return;
    };
    let actions = rr_intent_mech::rr3_extract_actions(&text);
    let acted = rr3_apply_actions(bus, &actions);
    let Some(reply) = rr3_turn_llm(bus, &text, mech) else {
        return;
    };
    let Some(speak) = rr3_turn_speak(bus, &reply, acted, mech) else {
        return;
    };
    println!(
        "[dialog] 轮完成 {}ms asr='{text}' reply='{reply}' actions={acted} {speak}",
        now_ms().saturating_sub(t0)
    );
    crate::mem::rr3_heap_mark("dialog", "done");
    rr3_print_mech(mech, now_ms());
}

/// ASR 收口：空文本/失败落机制终态，成功过闸门发 AsrDone。
fn rr3_turn_asr(
    bus: &Arc<Mutex<Bus>>,
    asr: Result<String, Rr3TransportError>,
    mech: &mut Rr3EspMech,
) -> Option<String> {
    let text = match asr {
        Ok(t) if !t.trim().is_empty() => t,
        Ok(_) => {
            mech.rr3_fail(Rr3ErrorCode::NoSpeech, now_ms());
            rr3_turn_finish(bus, mech, "识别为空文本，弃轮");
            return None;
        }
        Err(e) => {
            let code = rr3_mech_code("asr", e.kind);
            mech.rr3_fail(code, now_ms());
            rr3_turn_fail(
                bus,
                mech,
                &format!("ASR 失败（{}），弃轮: {}", code.name(), e.raw),
            );
            return None;
        }
    };
    crate::mem::rr3_heap_mark("dialog", "asr-ok");
    if !rr3_ev_gate(mech, Rr3TurnEvent::AsrDone) {
        rr3_turn_abort(bus, mech, "ASR 后机制闸门/事件中止");
        return None;
    }
    Some(text)
}

/// LLM 收口：失败按 kind 落机制终态，成功过闸门发 IntentDone。
fn rr3_turn_llm(bus: &Arc<Mutex<Bus>>, text: &str, mech: &mut Rr3EspMech) -> Option<String> {
    let reply = match rr3_llm_stage(text) {
        Ok(r) => rr3_cap_text(&r, RR3_CONTRACT_REPLY_MAX_BYTES as usize),
        Err(e) => {
            let code = rr3_mech_code("llm", e.kind);
            mech.rr3_fail(code, now_ms());
            rr3_turn_fail(
                bus,
                mech,
                &format!("LLM 失败（{}），弃轮: {}", code.name(), e.raw),
            );
            return None;
        }
    };
    crate::mem::rr3_heap_mark("dialog", "llm-ok");
    if !rr3_ev_gate(mech, Rr3TurnEvent::IntentDone) {
        rr3_turn_abort(bus, mech, "LLM 后机制闸门/事件中止");
        return None;
    }
    Some(reply)
}

/// 播报收口：失败落机制终态，成功依次消费 ActDone 与 VerifyOk/VerifySkipped。
fn rr3_turn_speak(
    bus: &Arc<Mutex<Bus>>,
    reply: &str,
    acted: usize,
    mech: &mut Rr3EspMech,
) -> Option<String> {
    let speak = match rr3_speak_stage(bus, reply, Some(&mut *mech)) {
        Ok(s) => s,
        Err(Rr3SpeakFail::Aborted) => {
            rr3_turn_abort(bus, mech, "播报阶段机制中止");
            return None;
        }
        Err(Rr3SpeakFail::Code(code)) => {
            mech.rr3_fail(code, now_ms());
            rr3_turn_fail(bus, mech, &format!("播报失败（{}），弃轮", code.name()));
            return None;
        }
    };
    if !rr3_ev_gate(mech, Rr3TurnEvent::ActDone) {
        rr3_turn_abort(bus, mech, "ActDone 被拒，中止");
        return None;
    }
    let verify = if acted == 0 {
        Rr3TurnEvent::VerifyOk
    } else {
        Rr3TurnEvent::VerifySkipped
    };
    if !rr3_ev_gate(mech, verify) {
        rr3_turn_abort(bus, mech, "收口事件被拒，中止");
        return None;
    }
    Some(speak)
}

/// 唤醒门控：ASR 文本 → 有效对话文本（Ack/Ignore 收口落机制终态并打印记录）。
fn rr3_wake_gate(bus: &Arc<Mutex<Bus>>, text: &str, mech: &mut Rr3EspMech) -> Option<String> {
    let now = now_ms();
    let last = rr3_last_wake();
    match rr3_wake_decide(text, &S3_WAKE_CFG, now, last) {
        Rr3WakeAction::Ignore => {
            mech.rr3_fail(Rr3ErrorCode::NoSpeech, now);
            rr3_turn_finish(bus, mech, &format!("未命中唤醒词，静默（ASR='{text}'）"));
            None
        }
        Rr3WakeAction::Ack => {
            rr3_mark_wake(now);
            rr3_wake_ack(bus, text, mech);
            None
        }
        Rr3WakeAction::Command(cmd) => {
            rr3_mark_wake(now);
            println!("[dialog] 唤醒命中，命令='{cmd}'");
            Some(cmd)
        }
        Rr3WakeAction::FollowUp => {
            rr3_mark_wake(now);
            Some(text.to_string())
        }
    }
}

/// 唤醒应答支路：固定 ack 播报并收口（机制事件/闸门/失败全部消费）。
fn rr3_wake_ack(bus: &Arc<Mutex<Bus>>, text: &str, mech: &mut Rr3EspMech) {
    if !rr3_ev_gate(mech, Rr3TurnEvent::IntentDone) {
        rr3_turn_abort(bus, mech, "唤醒应答 IntentDone 被拒");
        return;
    }
    let ack = S3_WAKE_CFG.ack.clone();
    let speak = match rr3_speak_stage(bus, &ack, Some(&mut *mech)) {
        Ok(s) => s,
        Err(Rr3SpeakFail::Aborted) => {
            rr3_turn_abort(bus, mech, "唤醒应答播报机制中止");
            return;
        }
        Err(Rr3SpeakFail::Code(code)) => {
            mech.rr3_fail(code, now_ms());
            rr3_turn_fail(bus, mech, &format!("唤醒应答播报失败（{}）", code.name()));
            return;
        }
    };
    if !rr3_wake_done(mech) {
        rr3_turn_abort(bus, mech, "唤醒应答收口事件被拒");
        return;
    }
    println!("[dialog] 唤醒应答 asr='{text}' ack='{ack}' {speak}");
    rr3_print_mech(mech, now_ms());
}

fn rr3_wake_done(mech: &mut Rr3EspMech) -> bool {
    rr3_ev_gate(mech, Rr3TurnEvent::ActDone) && rr3_ev_gate(mech, Rr3TurnEvent::VerifyOk)
}

/// 阶段闸门 + 事件推进（N-21/N-19 同口径：先 tick 再 on_event 并消费结果）。
fn rr3_ev_gate(mech: &mut Rr3EspMech, ev: Rr3TurnEvent) -> bool {
    mech.rr3_gate(now_ms()) && mech.rr3_ev(ev, now_ms())
}

/// 最近一次唤醒命中时刻（锁中毒不失效，同 `lock_bus` 纪律）。
fn rr3_last_wake() -> Option<u64> {
    *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner())
}

/// 记一次唤醒命中（跟进窗起点）。
fn rr3_mark_wake(now: u64) {
    *LAST_WAKE_MS.lock().unwrap_or_else(|p| p.into_inner()) = Some(now);
}

/// 弃轮收尾：表情回落 idle 并打印点名（不 panic，板其余功能照常）。
fn rr3_turn_end(bus: &Arc<Mutex<Bus>>, why: &str) {
    rr3_face(bus, "idle");
    println!("[dialog] {why}");
}

/// 正常弃轮收尾（唤醒忽略/空文本）：点名 + 打印机制记录。
fn rr3_turn_finish(bus: &Arc<Mutex<Bus>>, mech: &Rr3EspMech, why: &str) {
    rr3_turn_end(bus, why);
    rr3_print_mech(mech, now_ms());
}

/// 机制中止收尾（预算尽/事件拒绝）：点名 + 打印机制记录，不再补发事件。
fn rr3_turn_abort(bus: &Arc<Mutex<Bus>>, mech: &Rr3EspMech, why: &str) {
    rr3_turn_end(bus, why);
    rr3_print_mech(mech, now_ms());
}

/// 云端/播报失败收尾：先点名与机制记录，再尝试一句降级播报（契约 §4 不静默弃轮）。
fn rr3_turn_fail(bus: &Arc<Mutex<Bus>>, mech: &Rr3EspMech, why: &str) {
    rr3_turn_end(bus, why);
    rr3_print_mech(mech, now_ms());
    let speak = match rr3_speak_stage(bus, RR3_DEGRADE_TEXT, None) {
        Ok(s) => s,
        Err(Rr3SpeakFail::Code(c)) => format!("tts_fail={}", c.name()),
        Err(Rr3SpeakFail::Aborted) => "tts_fail=aborted".to_string(),
    };
    println!("[dialog] 降级播报 {speak}");
}

/// 轮末机制记录（JSON 字段与 host `rr3_json` 一致）+ 可读行。
fn rr3_print_mech(mech: &Rr3EspMech, now: u64) {
    println!("[dialog] {} | {}", mech.rr3_line(now), mech.rr3_json(now));
}
