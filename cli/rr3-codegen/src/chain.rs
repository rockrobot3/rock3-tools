// SPDX-License-Identifier: Apache-2.0
//! 全链路契约 → `rr-dialog-mech` 常量表生成与校验（S38-3）。
//! 真值点 `rock3-contracts/capability/chain-contract.toml`；校验状态/迁移/阶段/事件/
//! 错误码引用完整性、终态无出边、重试阶段次数下限与超时错误码存在性。

use std::path::Path;
use toml::Value;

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

fn rr3_emit_u64(name: &str, vals: &[u64]) -> String {
    let body: Vec<String> = vals.iter().map(|v| format!("    {v},\n")).collect();
    format!(
        "#[rustfmt::skip]\npub const {name}: [u64; {}] = [\n{}];\n",
        vals.len(),
        body.concat()
    )
}

fn rr3_emit_u8(name: &str, vals: &[u8]) -> String {
    let body: Vec<String> = vals.iter().map(|v| format!("    {v},\n")).collect();
    format!(
        "#[rustfmt::skip]\npub const {name}: [u8; {}] = [\n{}];\n",
        vals.len(),
        body.concat()
    )
}

fn rr3_emit_bool(name: &str, vals: &[bool]) -> String {
    let body: Vec<String> = vals.iter().map(|v| format!("    {v},\n")).collect();
    format!(
        "#[rustfmt::skip]\npub const {name}: [bool; {}] = [\n{}];\n",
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

struct Rr3ChainStages {
    names: Vec<String>,
    budgets: Vec<u64>,
    attempts: Vec<u8>,
    retry: Vec<bool>,
    timeouts: Vec<u8>,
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
    if !lists.states.contains(&from) || !lists.states.contains(&to) {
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

fn rr3_chain_text(
    turn_ms: u64,
    cancel_ms: u64,
    lists: &Rr3ChainLists,
    errors: &[String],
    error_retry: &[bool],
    stages: &Rr3ChainStages,
) -> String {
    let mut out = String::from(
        "// SPDX-License-Identifier: Apache-2.0\n\
         // @generated by rock3-tools/cli/rr3-codegen from rock3-contracts/capability/chain-contract.toml — DO NOT EDIT\n\n",
    );
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const TURN_DEADLINE_MS: u64 = {turn_ms};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const CANCEL_BUDGET_MS: u64 = {cancel_ms};\n"
    ));
    out.push_str(&rr3_emit_arr("STATE_NAMES", &lists.states));
    out.push_str(&rr3_emit_arr("STAGE_NAMES", &stages.names));
    out.push_str(&rr3_emit_u64("STAGE_BUDGET_MS", &stages.budgets));
    out.push_str(&rr3_emit_u8("STAGE_ATTEMPTS", &stages.attempts));
    out.push_str(&rr3_emit_bool("STAGE_RETRY", &stages.retry));
    out.push_str(&rr3_emit_u8("STAGE_TIMEOUT_IDX", &stages.timeouts));
    out.push_str(&rr3_emit_arr("EVENT_NAMES", &lists.events));
    out.push_str(&rr3_emit_arr("ERROR_NAMES", errors));
    out.push_str(&rr3_emit_bool("ERROR_RETRY", error_retry));
    out.push_str(&rr3_emit_arr("CANCEL_NAMES", &lists.reasons));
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
    let turn_ms = rr3_limit_u64(limits, "turn_deadline_ms", errs);
    let cancel_ms = rr3_limit_u64(limits, "cancel_budget_ms", errs);
    let lists = rr3_chain_lists(&doc, errs);
    let (errors, error_retry) = rr3_chain_errors(&doc, errs);
    let stages = rr3_chain_stages(&doc, &errors, errs);
    rr3_chain_trans(&doc, &lists, &stages.names, errs);
    rr3_chain_text(turn_ms, cancel_ms, &lists, &errors, &error_retry, &stages)
}

fn rr3_limit_u64(limits: &Value, key: &str, errs: &mut Vec<String>) -> u64 {
    let Some(v) = rr3_u64(limits, key) else {
        errs.push(format!("chain-contract [limits] 缺 {key}（数值）"));
        return 0;
    };
    v
}

fn rr3_limit_u64s(limits: &Value, key: &str, errs: &mut Vec<String>) -> Vec<u64> {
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

/// 云链路常量表（host/ESP 双栈同源）：从 `[limits]` 生成 `contract_gen.rs`，禁止字面量漂移。
pub(crate) fn rr3_cloud_gen(root: &Path, errs: &mut Vec<String>) -> String {
    let raw = crate::rr3_read(root, "rock3-contracts/capability/chain-contract.toml");
    let doc: Value = match raw.parse() {
        Ok(v) => v,
        Err(e) => {
            errs.push(format!("chain-contract.toml 解析失败（云常量）: {e}"));
            return String::new();
        }
    };
    let limits = rr3_sec(&doc, "limits");
    let http_ms = rr3_limit_u64(limits, "http_timeout_ms", errs);
    let retry_ms = rr3_limit_u64(limits, "cloud_retry_delay_ms", errs);
    let asr_attempts = rr3_limit_u64(limits, "cloud_asr_attempts", errs);
    let asr_delays = rr3_limit_u64s(limits, "cloud_asr_retry_delays_ms", errs);
    let llm_tokens = rr3_limit_u64(limits, "llm_max_tokens", errs);
    let reply_bytes = rr3_limit_u64(limits, "reply_max_bytes", errs);
    let heartbeat_ms = rr3_limit_u64(limits, "dialog_heartbeat_ms", errs);
    let heap_wait_ms = rr3_limit_u64(limits, "dialog_heap_wait_ms", errs);
    let host_attempts = rr3_limit_u64(limits, "asr_max_attempts", errs);
    let mut out = String::from(
        "// SPDX-License-Identifier: Apache-2.0\n\
         // @generated by rock3-tools/cli/rr3-codegen from rock3-contracts/capability/chain-contract.toml — DO NOT EDIT\n\n",
    );
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_HTTP_TIMEOUT_MS: u64 = {http_ms};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_RETRY_DELAY_MS: u64 = {retry_ms};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_ASR_ATTEMPTS: u32 = {asr_attempts};\n"
    ));
    out.push_str(&rr3_emit_u64("RR3_CONTRACT_ASR_RETRY_MS", &asr_delays));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_LLM_MAX_TOKENS: i64 = {llm_tokens};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_REPLY_MAX_BYTES: u64 = {reply_bytes};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_HEARTBEAT_MS: u64 = {heartbeat_ms};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_HEAP_WAIT_MS: u64 = {heap_wait_ms};\n"
    ));
    out.push_str(&format!(
        "#[rustfmt::skip]\npub const RR3_CONTRACT_HOST_ATTEMPTS: u32 = {host_attempts};\n"
    ));
    out
}
