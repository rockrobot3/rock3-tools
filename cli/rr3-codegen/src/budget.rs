// SPDX-License-Identifier: Apache-2.0
//! 契约预算代数校验（N-21）：最坏重试窗、阶段/认知/播报预算与尝试数同源。

use toml::Value;

use crate::chain::Rr3ChainStages;

pub(crate) fn rr3_limit_u64(limits: &Value, key: &str, errs: &mut Vec<String>) -> u64 {
    let Some(v) = limits
        .get(key)
        .and_then(Value::as_integer)
        .and_then(|i| u64::try_from(i).ok())
    else {
        errs.push(format!("chain-contract [limits] 缺 {key}（数值）"));
        return 0;
    };
    v
}

pub(crate) fn rr3_limit_u64s(limits: &Value, key: &str, errs: &mut Vec<String>) -> Vec<u64> {
    let Some(arr) = limits.get(key).and_then(Value::as_array) else {
        errs.push(format!("chain-contract [limits] 缺 {key}（数组）"));
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let Some(v) = item.as_integer().and_then(|x| u64::try_from(x).ok()) else {
            errs.push(format!("chain-contract [limits].{key}[{i}] 非 u64"));
            return Vec::new();
        };
        out.push(v);
    }
    out
}

struct Rr3BudgetLimits {
    http: u64,
    base: u64,
    min_ms: u64,
    asr_attempts: u64,
    asr_delays: Vec<u64>,
    llm_attempts: u64,
    tts_attempts: u64,
    turn: u64,
    play: u64,
}

fn rr3_budget_read(limits: &Value, errs: &mut Vec<String>) -> Rr3BudgetLimits {
    Rr3BudgetLimits {
        http: rr3_limit_u64(limits, "http_timeout_ms", errs),
        base: rr3_limit_u64(limits, "cloud_retry_delay_ms", errs),
        min_ms: rr3_limit_u64(limits, "cloud_retry_min_ms", errs),
        asr_attempts: rr3_limit_u64(limits, "cloud_asr_attempts", errs),
        asr_delays: rr3_limit_u64s(limits, "cloud_asr_retry_delays_ms", errs),
        llm_attempts: rr3_limit_u64(limits, "cloud_llm_attempts", errs),
        tts_attempts: rr3_limit_u64(limits, "cloud_tts_attempts", errs),
        turn: rr3_limit_u64(limits, "turn_deadline_ms", errs),
        play: rr3_limit_u64(limits, "play_budget_ms", errs),
    }
}

/// 单接口最坏重试窗（ms）：首调全额，重试减半且不低于契约下限，间隔取延迟表
/// 或退避基数（N-21 单一推导；host/ESP 传输层共用 `rr3_retry_timeout_ms`）。
fn rr3_worst_ms(
    timeout_ms: u64,
    attempts: u64,
    delays: &[u64],
    base_backoff: u64,
    min_ms: u64,
) -> u64 {
    let mut total = 0u64;
    for i in 1..=attempts {
        total += if i <= 1 {
            timeout_ms
        } else {
            (timeout_ms / 2).max(min_ms)
        };
        if i < attempts {
            total += delays
                .get((i - 1) as usize)
                .copied()
                .unwrap_or(base_backoff);
        }
    }
    total
}

fn rr3_stage_budget(
    stages: &Rr3ChainStages,
    name: &str,
    worst: u64,
    attempts: u64,
    limit_key: &str,
    errs: &mut Vec<String>,
) {
    let Some(ix) = stages.names.iter().position(|n| n == name) else {
        errs.push(format!("chain-contract 缺阶段 {name}（预算对账）"));
        return;
    };
    if stages.budgets[ix] < worst {
        errs.push(format!(
            "chain-contract 阶段预算矛盾: stage {name} timeout_ms={} < 最坏重试窗 {worst}",
            stages.budgets[ix]
        ));
    }
    if u64::from(stages.attempts[ix]) != attempts {
        errs.push(format!(
            "chain-contract 尝试数不同源: stage {name} max_attempts={} != limits.{limit_key}={attempts}",
            stages.attempts[ix]
        ));
    }
}

fn rr3_fixed_budget(
    stages: &Rr3ChainStages,
    name: &str,
    want: u64,
    label: &str,
    limit_key: &str,
    errs: &mut Vec<String>,
) {
    if let Some(ix) = stages.names.iter().position(|n| n == name) {
        if stages.budgets[ix] != want {
            errs.push(format!(
                "chain-contract {label}预算矛盾: stage {name} timeout_ms={} != limits.{limit_key}={want}",
                stages.budgets[ix]
            ));
        }
    }
}

/// 预算代数一致性（N-21）：阶段预算 >= 最坏重试窗、认知硬预算 >= 三段最坏窗
/// 之和、尝试数与云策略同源、播报预算独立且与 play/complete 阶段同值。
pub(crate) fn rr3_budget_errs(limits: &Value, stages: &Rr3ChainStages, errs: &mut Vec<String>) {
    let l = rr3_budget_read(limits, errs);
    let asr_worst = rr3_worst_ms(l.http, l.asr_attempts, &l.asr_delays, l.base, l.min_ms);
    let llm_worst = rr3_worst_ms(l.http, l.llm_attempts, &[], l.base, l.min_ms);
    let tts_worst = rr3_worst_ms(l.http, l.tts_attempts, &[], l.base, l.min_ms);
    let need = asr_worst + llm_worst + tts_worst;
    if l.turn < need {
        errs.push(format!(
            "chain-contract 认知预算矛盾: turn_deadline_ms={} < 三段最坏窗 {need}（{asr_worst}+{llm_worst}+{tts_worst}）",
            l.turn
        ));
    }
    let rows = [
        ("asr", asr_worst, l.asr_attempts, "cloud_asr_attempts"),
        ("intent", llm_worst, l.llm_attempts, "cloud_llm_attempts"),
        ("tts", tts_worst, l.tts_attempts, "cloud_tts_attempts"),
    ];
    for (name, worst, attempts, limit_key) in rows {
        rr3_stage_budget(stages, name, worst, attempts, limit_key, errs);
    }
    rr3_fixed_budget(stages, "play", l.play, "播报", "play_budget_ms", errs);
    rr3_fixed_budget(stages, "complete", l.turn, "收口", "turn_deadline_ms", errs);
}
