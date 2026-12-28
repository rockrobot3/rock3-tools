// SPDX-License-Identifier: Apache-2.0
//! dialog 单测（自同名内联模块原样迁出，判据不变）：WAV/裸 PCM 整样本校验、
//! 采样率与声道拒收、文本按字符边界截断。

use super::mech::{rr3_mech_code, Rr3EspMech};
use super::speak::{rr3_wait_until, rr3_wait_verdict, Rr3Wait};
use super::*;
use rr_cloud_proto::Rr3ErrKind;
use rr_dialog_mech::{Rr3CancelReason, Rr3ErrorCode, Rr3Turn, Rr3TurnEvent};

const GOLDEN_NORMAL: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/normal.json");
const GOLDEN_FAILURE: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/failure.json");
const GOLDEN_CANCEL: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/cancel.json");
const GOLDEN_TIMEOUT: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/timeout.json");
const GOLDEN_RETRY: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/retry.json");
const GOLDEN_QUOTA: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/quota.json");
const GOLDEN_SKIP: &str =
    include_str!("../../../../../rock3-contracts/wire/golden/dialog-turn/verify_skipped.json");

/// 合成最小 WAV（16 kHz mono 16 bit）。
fn wav_mono(rate: u32, pcm: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[test]
fn dlg_ok_mono_wav_raw() {
    let pcm = [0x01, 0x00, 0xFE, 0xFF];
    assert_eq!(rr3_dialog_body(&wav_mono(16_000, &pcm)).unwrap(), [1, -2]);
    assert_eq!(rr3_dialog_body(&pcm).unwrap(), [1, -2]);
}

#[test]
fn dlg_rej_odd_bytes() {
    assert!(rr3_dialog_body(&wav_mono(8_000, &[0, 0]))
        .unwrap_err()
        .contains("采样率"));
    let mut stereo = wav_mono(16_000, &[0, 0, 0, 0]);
    stereo[22] = 2; // channels
    assert!(rr3_dialog_body(&stereo).unwrap_err().contains("声道"));
    assert!(rr3_dialog_body(&[0, 1, 2]).unwrap_err().contains("整样本"));
    assert!(rr3_dialog_body(&[]).unwrap_err().contains("整样本"));
}

#[test]
fn cap_char_boundary() {
    assert_eq!(rr3_cap_text("你好世界", 6), "你好");
    assert_eq!(rr3_cap_text("abc", 3), "abc");
    assert_eq!(rr3_cap_text("你好", 1), "");
}

/// N-19：结构化 kind 映射契约错误码（与 host 同表；超时按接口分型）。
#[test]
fn dlg_mech_code_map() {
    assert_eq!(
        rr3_mech_code("asr", Rr3ErrKind::Timeout),
        Rr3ErrorCode::AsrTimeout
    );
    assert_eq!(
        rr3_mech_code("llm", Rr3ErrKind::Timeout),
        Rr3ErrorCode::LlmTimeout
    );
    assert_eq!(
        rr3_mech_code("tts", Rr3ErrKind::Timeout),
        Rr3ErrorCode::TtsTimeout
    );
    assert_eq!(rr3_mech_code("asr", Rr3ErrKind::Quota), Rr3ErrorCode::Quota);
    assert_eq!(
        rr3_mech_code("llm", Rr3ErrKind::Server),
        Rr3ErrorCode::Server5xx
    );
    assert_eq!(
        rr3_mech_code("tts", Rr3ErrKind::Unknown),
        Rr3ErrorCode::TtsUnsupported
    );
    assert_eq!(
        rr3_mech_code("asr", Rr3ErrKind::BadJson),
        Rr3ErrorCode::ParseError
    );
}

/// N-19：非法迁移注入 → mech_fail+1 且后续事件不再消费（零补发）。
#[test]
fn dlg_mech_invalid_event_aborts_once() {
    let mut m = Rr3EspMech::rr3_open(0);
    assert!(
        !m.rr3_ev(Rr3TurnEvent::IntentDone, 10),
        "Listening 下 IntentDone 非法"
    );
    assert_eq!(m.rr3_fail_count(), 1);
    assert!(m.rr3_aborted());
    assert!(!m.rr3_ev(Rr3TurnEvent::AsrDone, 20), "已中止不得再推进");
    assert_eq!(m.rr3_fail_count(), 1, "中止后不得重复计 fail");
    let line = m.rr3_line(30);
    assert!(line.contains("state=") && line.contains("stage="), "{line}");
}

/// N-19：轮末机制记录字段与 host `rr3_json` 完全同键（8 键）。
#[test]
fn dlg_mech_json_fields() {
    let m = Rr3EspMech::rr3_open(0);
    let j: serde_json::Value = serde_json::from_str(&m.rr3_json(50)).unwrap();
    for key in [
        "state",
        "stage",
        "attempts",
        "error",
        "cancel",
        "elapsed_ms",
        "effect_verified",
        "marks",
    ] {
        assert!(j.get(key).is_some(), "缺字段 {key}: {j}");
    }
    assert_eq!(j["marks"].as_array().unwrap().len(), 11);
    assert_eq!(j["state"], "Listening");
}

fn golden_step(t: &mut Rr3Turn, step: &serde_json::Value) -> Result<(), String> {
    let at = step["at_ms"].as_u64().ok_or("at_ms")?;
    match step["kind"].as_str().ok_or("kind")? {
        "event" => {
            let name = step["value"].as_str().ok_or("value")?;
            let ev = Rr3TurnEvent::from_name(name).ok_or_else(|| format!("事件未定义: {name}"))?;
            t.on_event(ev, at).map_err(|e| format!("{name}: {e:?}"))?;
        }
        "fail" => {
            let name = step["code"].as_str().ok_or("code")?;
            let code =
                Rr3ErrorCode::from_name(name).ok_or_else(|| format!("错误码未定义: {name}"))?;
            t.on_fail(code, at).map_err(|e| format!("{name}: {e:?}"))?;
        }
        "tick" => {
            let _ = t.tick(at);
        }
        other => return Err(format!("未知步骤类型: {other}")),
    }
    Ok(())
}

fn golden_run(raw: &str) -> Result<(), String> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let mut t = Rr3Turn::new(0);
    for step in v["steps"].as_array().ok_or("缺 steps")? {
        golden_step(&mut t, step)?;
    }
    let exp = &v["expect"];
    if t.state().name() != exp["state"].as_str().ok_or("expect.state")? {
        return Err(format!("state={} want={}", t.state().name(), exp["state"]));
    }
    if t.error().map(Rr3ErrorCode::name) != exp["error"].as_str() {
        return Err(format!(
            "error={:?} want={}",
            t.error().map(Rr3ErrorCode::name),
            exp["error"]
        ));
    }
    if t.cancel_reason().map(Rr3CancelReason::name) != exp["cancel"].as_str() {
        return Err(format!(
            "cancel={:?} want={}",
            t.cancel_reason().map(Rr3CancelReason::name),
            exp["cancel"]
        ));
    }
    if u64::from(t.attempts()) != exp["attempts"].as_u64().ok_or("expect.attempts")? {
        return Err(format!(
            "attempts={} want={}",
            t.attempts(),
            exp["attempts"]
        ));
    }
    let last_at = v["steps"]
        .as_array()
        .and_then(|a| a.last())
        .and_then(|s| s["at_ms"].as_u64())
        .ok_or("last at_ms")?;
    let rec = t.record(last_at);
    if rec.elapsed_ms != exp["elapsed_ms"].as_u64().ok_or("expect.elapsed_ms")? {
        return Err(format!(
            "elapsed_ms={} want={}",
            rec.elapsed_ms, exp["elapsed_ms"]
        ));
    }
    if let Some(want) = exp["effect_verified"].as_bool() {
        if rec.effect_verified != want {
            return Err(format!(
                "effect_verified={} want={want}",
                rec.effect_verified
            ));
        }
    }
    Ok(())
}

/// R2-d：播放等待三态判定（失败增量优先；无增量继续等）。
#[test]
fn dlg_wait_verdict_three_state() {
    assert_eq!(rr3_wait_verdict(0, 0, (0, 0)), None);
    assert_eq!(rr3_wait_verdict(10, 0, (0, 0)), Some(Rr3Wait::Played));
    assert_eq!(rr3_wait_verdict(0, 1, (0, 0)), Some(Rr3Wait::Stopped));
    assert_eq!(
        rr3_wait_verdict(10, 1, (0, 0)),
        Some(Rr3Wait::Stopped),
        "失败增量优先，不冒充播完"
    );
    assert_eq!(rr3_wait_verdict(10, 0, (10, 0)), None, "基线之后无新增");
}

/// R2-d 负例：`wait_played` 超窗返回 Timeout（不得冒充 Played）；取消回 Stopped。
#[test]
fn dlg_wait_timeout_negative() {
    let clock = std::cell::Cell::new(0u64);
    let w = rr3_wait_until(
        100,
        || clock.get(),
        || None,
        || false,
        || clock.set(clock.get().saturating_add(60)),
    );
    assert_eq!(w, Rr3Wait::Timeout, "无推进且超窗必须回 Timeout");
    let clock = std::cell::Cell::new(0u64);
    let w = rr3_wait_until(
        100,
        || clock.get(),
        || None,
        || true,
        || clock.set(clock.get().saturating_add(10)),
    );
    assert_eq!(w, Rr3Wait::Stopped, "取消优先于超窗");
    let clock = std::cell::Cell::new(0u64);
    let w = rr3_wait_until(
        100,
        || clock.get(),
        || Some(Rr3Wait::Played),
        || false,
        || clock.set(clock.get().saturating_add(10)),
    );
    assert_eq!(w, Rr3Wait::Played, "增量到达即收敛");
}

/// R1-d：取消/显式停播后 `tts_fail` 收敛上界 50ms（超窗回 Timeout 不冒充播完）。
#[test]
fn dlg_stop_converge_50ms() {
    use super::speak::RR3_STOP_CONVERGE_MS;
    assert_eq!(RR3_STOP_CONVERGE_MS, 50, "取消收敛上界 50ms");
    let clock = std::cell::Cell::new(0u64);
    let w = rr3_wait_until(
        RR3_STOP_CONVERGE_MS,
        || clock.get(),
        || None,
        || false,
        || clock.set(clock.get().saturating_add(5)),
    );
    assert_eq!(w, Rr3Wait::Timeout, "未收敛必须回 Timeout");
    let clock = std::cell::Cell::new(0u64);
    let w = rr3_wait_until(
        RR3_STOP_CONVERGE_MS,
        || clock.get(),
        || Some(Rr3Wait::Played),
        || false,
        || clock.set(clock.get().saturating_add(5)),
    );
    assert_eq!(w, Rr3Wait::Played, "tts_fail 增量到达即收敛");
}

/// N-19：ESP 侧跑与 host 同一组契约黄金向量（共享行为套件）。
#[test]
fn dlg_golden_vectors_match() {
    for (name, raw) in [
        ("normal", GOLDEN_NORMAL),
        ("failure", GOLDEN_FAILURE),
        ("cancel", GOLDEN_CANCEL),
        ("timeout", GOLDEN_TIMEOUT),
        ("retry", GOLDEN_RETRY),
        ("quota", GOLDEN_QUOTA),
        ("verify_skipped", GOLDEN_SKIP),
    ] {
        golden_run(raw).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
