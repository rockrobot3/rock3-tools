// SPDX-License-Identifier: Apache-2.0
//! `flow` 子命令（U13）：流程账本读面（`list` / `get --op <operation_id>`）。
//!
//! 查询走 `rr3.ctl.flow.list` / `rr3.ctl.flow.get`（一次性 ctl 连接，与其余查询同口径）；
//! 渲染按运维可读表给出 OPERATION/FLOW/PHASE/STEP/TRY/UPDATED_MS，损坏文件单列点名；
//! 不本地判据、不绕过 rrd 鉴权。

use serde_json::{json, Value};

use super::render::{cell, cell_bool, render_table};

const RR3_FLOW_USAGE: &str = "flow 需要子命令：list | get --op <operation_id>";

pub fn rr3_flow_run(bus: &str, rest: &[String]) -> Result<String, String> {
    let (method, params) = rr3_flow_args(rest)?;
    let env = super::rr3_ctl_query(bus, &method, &params)?;
    super::rr3_ctl_ensure("flow", &env)?;
    rr3_flow_render(&method, &env)
}

pub(super) fn rr3_flow_args(rest: &[String]) -> Result<(String, Value), String> {
    let Some(sub) = rest.first().map(String::as_str) else {
        return Err(RR3_FLOW_USAGE.to_string());
    };
    if sub == "list" {
        if rest.len() != 1 {
            return Err("flow list 不接受额外参数".to_string());
        }
        return Ok(("rr3.ctl.flow.list".to_string(), json!({})));
    }
    if sub == "get" {
        let op = rr3_flow_op_flag(&rest[1..])?;
        return Ok(("rr3.ctl.flow.get".to_string(), json!({"operation_id": op})));
    }
    Err(format!("未知 flow 子命令 {sub}（{RR3_FLOW_USAGE}）"))
}

fn rr3_flow_op_flag(rest: &[String]) -> Result<String, String> {
    let [flag, op] = rest else {
        return Err("flow get 需要 --op <operation_id>".to_string());
    };
    if flag != "--op" {
        return Err(format!("未知参数 {flag}（flow get 只认 --op）"));
    }
    if op.is_empty() || op.starts_with('-') {
        return Err("--op 缺 operation_id".to_string());
    }
    Ok(op.clone())
}

pub(super) fn rr3_flow_render(method: &str, env: &Value) -> Result<String, String> {
    let Some(result) = env.get("result") else {
        return Err("flow: 应答缺 result".to_string());
    };
    if method == "rr3.ctl.flow.get" {
        return rr3_flow_one(result);
    }
    rr3_flow_list(result)
}

fn rr3_flow_list(result: &Value) -> Result<String, String> {
    let Some(flows) = result.get("flows").and_then(Value::as_array) else {
        return Err("flow: 应答缺 result.flows 数组".to_string());
    };
    let rows: Vec<Vec<String>> = flows.iter().map(rr3_flow_row).collect();
    let mut out = render_table(
        &["OPERATION", "FLOW", "PHASE", "STEP", "TRY", "UPDATED_MS"],
        &rows,
    );
    if flows.is_empty() {
        out.push_str("（无流程实例）\n");
    }
    out.push_str(&rr3_flow_corrupt(result));
    Ok(out)
}

fn rr3_flow_row(f: &Value) -> Vec<String> {
    vec![
        cell(f, "operation_id"),
        cell(f, "flow_id"),
        cell(f, "phase"),
        cell(f, "step"),
        cell(f, "attempt"),
        cell(f, "updated_ms"),
    ]
}

fn rr3_flow_corrupt(result: &Value) -> String {
    let n = result.get("corrupt").and_then(Value::as_u64).unwrap_or(0);
    if n == 0 {
        return String::new();
    }
    let files = result
        .get("corrupt_files")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
    format!("损坏文件 {n} 份: {}\n", files.join(", "))
}

fn rr3_flow_one(result: &Value) -> Result<String, String> {
    match result.get("flow") {
        Some(v) if !v.is_null() => Ok(rr3_flow_detail(v)),
        Some(_) => Ok("（无此流程实例）\n".to_string()),
        None => Err("flow: 应答缺 result.flow".to_string()),
    }
}

fn rr3_flow_detail(f: &Value) -> String {
    let mut out = String::new();
    for (k, v) in [
        ("operation_id", cell(f, "operation_id")),
        ("flow_id", cell(f, "flow_id")),
        ("phase", cell(f, "phase")),
        ("step", cell(f, "step")),
        ("ok", cell_bool(f, "ok")),
        ("attempt", cell(f, "attempt")),
        ("idempotency_key", cell(f, "idempotency_key")),
        ("created_ms", cell(f, "created_ms")),
        ("updated_ms", cell(f, "updated_ms")),
    ] {
        out.push_str(&format!("{k} = {v}\n"));
    }
    out.push_str(&rr3_flow_steps(f));
    out.push_str(&format!(
        "result = {}\n",
        f.get("result").cloned().unwrap_or(Value::Null)
    ));
    out.push_str(&format!(
        "next = {}\n",
        f.get("next").cloned().unwrap_or(Value::Null)
    ));
    out
}

fn rr3_flow_steps(f: &Value) -> String {
    let Some(steps) = f.get("steps").and_then(Value::as_array) else {
        return "steps = ?\n".to_string();
    };
    let rows: Vec<Vec<String>> = steps
        .iter()
        .map(|s| vec![cell(s, "id"), cell(s, "status")])
        .collect();
    format!("steps:\n{}", render_table(&["ID", "STATUS"], &rows))
}
