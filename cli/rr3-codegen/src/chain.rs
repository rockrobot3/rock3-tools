// SPDX-License-Identifier: Apache-2.0
//! 全链路契约 → `rr-dialog-mech` 常量表生成与校验（S38-3）。
//! 真值点 `rock3-contracts/capability/chain-contract.toml`；校验状态/迁移/阶段/事件/
//! 错误码引用完整性、终态无出边、重试阶段次数下限与超时错误码存在性。

use std::path::Path;
use toml::Value;

use crate::budget::rr3_limit_u64;

pub(crate) const OUT: &str = "rock3-base/runtime/mechanisms/rr-dialog-mech/src/generated.rs";
pub(crate) const CLOUD_OUT: &str =
    "rock3-base/runtime/mechanisms/rr-cloud-proto/src/contract_gen.rs";

fn rr3_sec<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(v)
}

fn rr3_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn rr3_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key)
        .and_then(Value::as_integer)
        .and_then(|i| u64::try_from(i).ok())
}

fn rr3_bool(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

fn rr3_strs(v: &Value, key: &str) -> Result<Vec<String>, String> {
    let Some(arr) = v.get(key).and_then(Value::as_array) else {
        return Err(format!("缺数组 {key}"));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let Some(s) = item.as_str() else {
            return Err(format!("{key}[{i}] 非字符串"));
        };
        out.push(s.to_string());
    }
    Ok(out)
}

fn rr3_tables<'a>(v: &'a Value, key: &str) -> Result<Vec<&'a Value>, String> {
    let Some(arr) = v.get(key).and_then(Value::as_array) else {
        return Err(format!("缺数组 {key}"));
    };
    if arr.iter().any(|x| !x.is_table()) {
        return Err(format!("{key} 含非表项"));
    }
    Ok(arr.iter().collect())
}

fn rr3_strs_sec(doc: &Value, sec: &str, key: &str, errs: &mut Vec<String>) -> Vec<String> {
    rr3_strs(rr3_sec(doc, sec), key).unwrap_or_else(|e| {
        errs.push(format!("chain-contract [{sec}].{key}: {e}"));
        Vec::new()
    })
}

fn rr3_tables_sec<'a>(doc: &'a Value, key: &str, errs: &mut Vec<String>) -> Vec<&'a Value> {
    rr3_tables(doc, key).unwrap_or_else(|e| {
        errs.push(format!("chain-contract [[{key}]]: {e}"));
        Vec::new()
    })
}

fn rr3_unique(list: &[String], tag: &str, errs: &mut Vec<String>) {
    for (i, s) in list.iter().enumerate() {
        if list[..i].iter().any(|x| x == s) {
            errs.push(format!("{tag} 重复: {s}"));
        }
    }
}

fn rr3_emit_arr(name: &str, vals: &[String]) -> String {
    let body: Vec<String> = vals.iter().map(|s| format!("    \"{s}\",\n")).collect();
    format!(
        "#[rustfmt::skip]\npub const {name}: [&str; {}] = [\n{}];\n",
        vals.len(),
        body.concat()
    )
}

pub(crate) fn rr3_vals<T: std::fmt::Display>(name: &str, ty: &str, vals: &[T]) -> String {
    let body: Vec<String> = vals.iter().map(|v| format!("    {v},\n")).collect();
    format!(
        "#[rustfmt::skip]\npub const {name}: [{ty}; {}] = [\n{}];\n",
        vals.len(),
        body.concat()
    )
}

struct Rr3ChainLists {
    states: Vec<String>,
    terminal: Vec<String>,
    events: Vec<String>,
    reasons: Vec<String>,
}

fn rr3_chain_lists(doc: &Value, errs: &mut Vec<String>) -> Rr3ChainLists {
    let states = rr3_strs_sec(doc, "states", "all", errs);
    let terminal = rr3_strs_sec(doc, "states", "terminal", errs);
    let events = rr3_strs_sec(doc, "events", "all", errs);
    let reasons = rr3_strs_sec(doc, "cancel", "reasons", errs);
    rr3_unique(&states, "state", errs);
    rr3_unique(&events, "event", errs);
    rr3_unique(&reasons, "cancel", errs);
    for t in &terminal {
        if !states.contains(t) {
            errs.push(format!("terminal 未在 states: {t}"));
        }
    }
    Rr3ChainLists {
        states,
        terminal,
        events,
        reasons,
    }
}

fn rr3_chain_errors(doc: &Value, errs: &mut Vec<String>) -> (Vec<String>, Vec<bool>) {
    let mut codes = Vec::new();
    let mut retry = Vec::new();
    for e in rr3_tables_sec(doc, "errors", errs) {
        let (Some(code), Some(r)) = (rr3_str(e, "code"), rr3_bool(e, "retryable")) else {
            errs.push(format!("chain-contract [[errors]] 缺 code/retryable: {e}"));
            continue;
        };
        codes.push(code);
        retry.push(r);
    }
    rr3_unique(&codes, "error", errs);
    (codes, retry)
}

pub(crate) struct Rr3ChainStages {
    pub(crate) names: Vec<String>,
    pub(crate) budgets: Vec<u64>,
    pub(crate) attempts: Vec<u8>,
    pub(crate) retry: Vec<bool>,
    pub(crate) timeouts: Vec<u8>,
}

fn rr3_stage_parts(st: &Value, errors: &[String]) -> Result<(String, u64, u8, bool, u8), String> {
    let Some(name) = rr3_str(st, "name") else {
        return Err("stage 缺 name".into());
    };
    let Some(timeout) = rr3_u64(st, "timeout_ms") else {
        return Err(format!("stage {name} 缺 timeout_ms"));
    };
    let Some(attempts) = st
        .get("max_attempts")
        .and_then(Value::as_integer)
        .and_then(|i| u8::try_from(i).ok())
    else {
        return Err(format!("stage {name} max_attempts 非 u8"));
    };
    let Some(retry) = rr3_bool(st, "retryable") else {
        return Err(format!("stage {name} 缺 retryable"));
    };
    let Some(code) = rr3_str(st, "timeout_code") else {
        return Err(format!("stage {name} 缺 timeout_code"));
    };
    let Some(idx) = errors.iter().position(|c| *c == code) else {
        return Err(format!("stage {name} timeout_code 未定义: {code}"));
    };
    Ok((name, timeout, attempts, retry, idx as u8))
}

fn rr3_check_stage(
    st: &Value,
    errors: &[String],
    errs: &mut Vec<String>,
) -> Result<(String, u64, u8, bool, u8), String> {
    let (name, timeout, attempts, retry, idx) = rr3_stage_parts(st, errors)?;
    if attempts == 0 {
        errs.push(format!("stage {name} max_attempts 必须 >=1"));
    }
    if retry && attempts < 2 {
        errs.push(format!("stage {name} retryable 需 max_attempts>=2"));
    }
    Ok((name, timeout, attempts, retry, idx))
}

fn rr3_chain_stages(doc: &Value, errors: &[String], errs: &mut Vec<String>) -> Rr3ChainStages {
    let mut out = Rr3ChainStages {
        names: Vec::new(),
        budgets: Vec::new(),
        attempts: Vec::new(),
        retry: Vec::new(),
        timeouts: Vec::new(),
    };
    for st in rr3_tables_sec(doc, "stages", errs) {
        match rr3_check_stage(st, errors, errs) {
            Ok((n, b, a, r, ti)) => {
                out.names.push(n);
                out.budgets.push(b);
                out.attempts.push(a);
                out.retry.push(r);
                out.timeouts.push(ti);
            }
            Err(e) => errs.push(e),
        }
    }
    rr3_unique(&out.names, "stage", errs);
    out
}

fn rr3_check_trans(
    tr: &Value,
    lists: &Rr3ChainLists,
    stages: &[String],
    errs: &mut Vec<String>,
) -> String {
    let from = rr3_str(tr, "from").unwrap_or_default();
    let ev = rr3_str(tr, "event").unwrap_or_default();
    let to = rr3_str(tr, "to").unwrap_or_default();
    let stage = rr3_str(tr, "stage").unwrap_or_default();
    if [&from, &to].iter().any(|s| !lists.states.contains(*s)) {
        errs.push(format!("迁移状态未定义: {from}->{to}"));
    }
    if lists.terminal.contains(&from) {
        errs.push(format!("终态 {from} 不得有出边"));
    }
    if !lists.events.contains(&ev) || ev == "cancel" {
        errs.push(format!("迁移事件非法: {ev}"));
    }
    if !stages.contains(&stage) {
        errs.push(format!("迁移阶段未定义: {stage}"));
    }
    ev
}

fn rr3_chain_trans(doc: &Value, lists: &Rr3ChainLists, stages: &[String], errs: &mut Vec<String>) {
    let mut seen = Vec::new();
    for tr in rr3_tables_sec(doc, "transitions", errs) {
        seen.push(rr3_check_trans(tr, lists, stages, errs));
    }
    for ev in lists.events.iter().filter(|e| *e != "cancel") {
        if !seen.contains(ev) {
            errs.push(format!("事件 {ev} 无迁移"));
        }
    }
}

struct Rr3ChainCfg {
    turn_ms: u64,
    play_ms: u64,
    cancel_ms: u64,
    backoff_ms: u64,
    action_phase: String,
    barge_in: String,
}
fn rr3_enum_field(sec: &Value, key: &str, allowed: &[&str], errs: &mut Vec<String>) -> String {
    let val = rr3_str(sec, key).unwrap_or_default();
    if !allowed.contains(&val.as_str()) {
        errs.push(format!(
            "chain-contract [defaults].{key} 非法值 {val:?}（允许 {allowed:?}）"
        ));
    }
    val
}
fn rr3_chain_cfg(doc: &Value, limits: &Value, errs: &mut Vec<String>) -> Rr3ChainCfg {
    let defs = rr3_sec(doc, "defaults");
    Rr3ChainCfg {
        turn_ms: rr3_limit_u64(limits, "turn_deadline_ms", errs),
        play_ms: rr3_limit_u64(limits, "play_budget_ms", errs),
        cancel_ms: rr3_limit_u64(limits, "cancel_budget_ms", errs),
        backoff_ms: rr3_limit_u64(limits, "retry_backoff_ms", errs),
        action_phase: rr3_enum_field(defs, "action_phase", &["intent", "say"], errs),
        barge_in: rr3_enum_field(
            defs,
            "barge_in_default",
            &["none", "echo_guard", "aec"],
            errs,
        ),
    }
}

fn rr3_chain_consts(cfg: &Rr3ChainCfg) -> String {
    let mut out = String::new();
    let nums = [
        ("TURN_DEADLINE_MS", cfg.turn_ms),
        ("PLAY_BUDGET_MS", cfg.play_ms),
        ("CANCEL_BUDGET_MS", cfg.cancel_ms),
        ("RETRY_BACKOFF_MS", cfg.backoff_ms),
    ];
    for (name, val) in nums {
        out.push_str(&format!(
            "#[rustfmt::skip]\npub const {name}: u64 = {val};\n"
        ));
    }
    let strs = [
        ("ACTION_PHASE_DEFAULT", &cfg.action_phase),
        ("BARGE_IN_DEFAULT", &cfg.barge_in),
    ];
    for (name, val) in strs {
        out.push_str(&format!(
            "#[rustfmt::skip]\npub const {name}: &str = \"{val}\";\n"
        ));
    }
    out
}

fn rr3_chain_key_errs(keys: &[String], k: &str, errs: &mut Vec<String>) {
    let valid = [
        !k.is_empty(),
        k.chars().all(|c| {
            [c.is_ascii_lowercase(), c.is_ascii_digit(), c == '_']
                .iter()
                .any(|x| *x)
        }),
    ]
    .iter()
    .all(|x| *x);
    if !valid {
        errs.push(format!("chain-contract [counters].keys 非法键名: {k:?}"));
    }
    if keys.iter().any(|x| x == k) {
        errs.push(format!("chain-contract [counters].keys 重复: {k}"));
    }
}

fn rr3_chain_counters(doc: &Value, errs: &mut Vec<String>) -> Vec<String> {
    let mut keys = Vec::new();
    for k in rr3_strs_sec(doc, "counters", "keys", errs) {
        rr3_chain_key_errs(&keys, &k, errs);
        keys.push(k);
    }
    if keys.is_empty() {
        errs.push("chain-contract [counters].keys 不得为空".to_string());
    }
    keys
}

fn rr3_chain_cnts(keys: &[String]) -> String {
    let mut out = String::new();
    for k in keys {
        let name = format!("CNT_{}", k.to_uppercase());
        out.push_str(&format!(
            "#[rustfmt::skip]\npub const {name}: &str = \"{k}\";\n"
        ));
    }
    out
}

fn rr3_chain_text(
    cfg: &Rr3ChainCfg,
    lists: &Rr3ChainLists,
    errors: &[String],
    error_retry: &[bool],
    stages: &Rr3ChainStages,
    counters: &[String],
) -> String {
    let mut out = String::from(
        "// SPDX-License-Identifier: Apache-2.0\n\
         // @generated by rock3-tools/cli/rr3-codegen from rock3-contracts/capability/chain-contract.toml — DO NOT EDIT\n\n",
    );
    out.push_str(&rr3_chain_consts(cfg));
    out.push_str(&rr3_emit_arr("STATE_NAMES", &lists.states));
    out.push_str(&rr3_emit_arr("STAGE_NAMES", &stages.names));
    out.push_str(&rr3_vals("STAGE_BUDGET_MS", "u64", &stages.budgets));
    out.push_str(&rr3_vals("STAGE_ATTEMPTS", "u8", &stages.attempts));
    out.push_str(&rr3_vals("STAGE_RETRY", "bool", &stages.retry));
    out.push_str(&rr3_vals("STAGE_TIMEOUT_IDX", "u8", &stages.timeouts));
    out.push_str(&rr3_emit_arr("EVENT_NAMES", &lists.events));
    out.push_str(&rr3_emit_arr("ERROR_NAMES", errors));
    out.push_str(&rr3_vals("ERROR_RETRY", "bool", error_retry));
    out.push_str(&rr3_emit_arr("CANCEL_NAMES", &lists.reasons));
    out.push_str(&rr3_chain_cnts(counters));
    out.push_str(&rr3_emit_arr("COUNTER_KEYS", counters));
    out
}

pub(crate) fn rr3_chain_gen(root: &Path, errs: &mut Vec<String>) -> String {
    let raw = crate::rr3_read(root, "rock3-contracts/capability/chain-contract.toml");
    let doc: Value = match raw.parse() {
        Ok(v) => v,
        Err(e) => {
            errs.push(format!("chain-contract.toml 解析失败: {e}"));
            return String::new();
        }
    };
    let schema = doc.get("schema_version").and_then(Value::as_integer);
    if schema != Some(1) {
        errs.push(format!(
            "chain-contract schema_version 须为 1（实际 {schema:?}）"
        ));
    }
    if rr3_str(&doc, "contract").as_deref() != Some("chain-contract") {
        errs.push("chain-contract contract 字段须为 chain-contract".to_string());
    }
    let limits = rr3_sec(&doc, "limits");
    let cfg = rr3_chain_cfg(&doc, limits, errs);
    let lists = rr3_chain_lists(&doc, errs);
    let (errors, error_retry) = rr3_chain_errors(&doc, errs);
    let stages = rr3_chain_stages(&doc, &errors, errs);
    let counters = rr3_chain_counters(&doc, errs);
    rr3_chain_trans(&doc, &lists, &stages.names, errs);
    crate::budget::rr3_budget_errs(limits, &stages, errs);
    rr3_chain_text(&cfg, &lists, &errors, &error_retry, &stages, &counters)
}
