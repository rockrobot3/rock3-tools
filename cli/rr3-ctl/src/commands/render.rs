// SPDX-License-Identifier: Apache-2.0
//! ctl 应答的人读渲染面：等宽表、附加行与各命令的格式化。
//!
//! 信封 → 文本是纯函数面（不碰连接、不认 rrd 状态）：`format_*` 逐命令把
//! `result` 摊成表与附加行，缺字段按 fail-closed 回错或 `?` 占位，不拿 0/空
//! 值冒充；表宽按 `chars` 计（中文一列宽），空段只打 `（无）`。
//! 装配/契约两个快照读面的渲染在 `surface.rs`（同层，共用本文件的表与取数件）。

use serde_json::Value;

/// 渲染一张等宽对齐的文本表（列宽由数据决定，中文字符按 chars 计）
pub(super) fn render_table(header: &[&str], rows: &[Vec<String>]) -> String {
    let widths = rr3_table_widths(header, rows);
    let line = |cells: &[String]| -> String {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c:<width$}", width = widths[i]))
            .collect::<Vec<_>>()
            .join("  ")
            // 末列对齐补出的尾随空格不进输出：对齐是列间的，行尾留着只有噪声
            .trim_end()
            .to_string()
    };
    let mut out = line(&header.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    out.push('\n');
    for r in rows {
        out.push_str(&line(r));
        out.push('\n');
    }
    out
}

/// 列宽（由表头与数据决定，中文字符按 chars 计）。
fn rr3_table_widths(header: &[&str], rows: &[Vec<String>]) -> Vec<usize> {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        rr3_width_row(&mut widths, r);
    }
    widths
}

/// 一行的列宽推进（同列取最大）。
fn rr3_width_row(widths: &mut [usize], r: &[String]) {
    for (i, cell) in r.iter().enumerate() {
        widths[i] = widths[i].max(cell.chars().count());
    }
}

/// 单元格取值：字符串去引号、数字原样、缺字段显式 `?`（两种缺失不混用一种写法）
pub(super) fn cell(v: &Value, key: &str) -> String {
    let v = &v[key];
    if let Some(s) = v.as_str() {
        s.to_string()
    } else {
        rr3_cell_num(v)
    }
}

/// 数字原样、缺字段显式 `?`。
fn rr3_cell_num(v: &Value) -> String {
    v.as_u64().map_or("?".to_string(), |n| n.to_string())
}

/// 布尔渲染：`yes` / `no`；缺字段或非布尔显式 `?`（与数字口径同一条）。
/// 批1167 起是**全工具唯一**的布尔口径（wiring/contracts 的原 `true`/`false` 副本
/// 退场）——同一份输出里两种布尔词会让运维读错列。
pub(super) fn cell_bool(v: &Value, key: &str) -> String {
    v[key].as_bool().map_or("?".to_string(), |b| {
        if b { "yes" } else { "no" }.to_string()
    })
}

/// `ctl.ota` 成功回执：message 全文人读（在线下载/验签/写槽/上膛/切引导四步）。
pub(super) fn format_ota(envelope: &Value) -> Result<String, String> {
    let Some(result) = envelope.get("result") else {
        return Err("ota: 应答缺 result".to_string());
    };
    let msg = result.get("message").and_then(Value::as_str).unwrap_or("");
    if msg.is_empty() {
        return Err("ota: 应答缺 message".to_string());
    }
    Ok(msg.to_string())
}

/// 三态值单元格：null 显式 `-`（未落盘/缺档），布尔 yes/no，数字原样。
fn cell_val(v: &Value) -> String {
    match v {
        Value::Null => "-".to_string(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => "?".to_string(),
    }
}

/// `ctl.cfg` 三态聚合读面：saved/active/pending 逐键成表，漂移条数单列。
pub(super) fn format_cfg(envelope: &Value) -> Result<String, String> {
    let Some(result) = envelope.get("result") else {
        return Err("cfg: 应答缺 result".to_string());
    };
    if result.get("available").and_then(Value::as_bool) != Some(true) {
        let reason = result.get("reason").and_then(Value::as_str).unwrap_or("?");
        return Ok(format!("不可得：{reason}\n"));
    }
    let Some(entries) = result.get("entries").and_then(Value::as_array) else {
        return Err("cfg: 应答缺 result.entries 数组".to_string());
    };
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|e| {
            vec![
                cell(e, "target"),
                cell(e, "name"),
                cell(e, "key"),
                cell_val(&e["saved"]),
                cell_val(&e["active"]),
                cell_val(&e["pending"]),
                cell_bool(e, "in_sync"),
            ]
        })
        .collect();
    let mut out = render_table(
        &[
            "TARGET", "NAME", "KEY", "SAVED", "ACTIVE", "PENDING", "SYNC",
        ],
        &rows,
    );
    let Some(drift) = result.get("drift").and_then(Value::as_u64) else {
        return Err("cfg: 应答缺 result.drift 整数".to_string());
    };
    out.push_str(&format!(
        "三态汇总：profile={} 条目={} 漂移={drift}\n",
        cell(result, "profile"),
        rows.len()
    ));
    Ok(out)
}

pub(super) fn format_status(envelope: &Value) -> Result<String, String> {
    let (result, modules) = rr3_ctl_modules(envelope)?;
    let rows: Vec<Vec<String>> = modules
        .iter()
        .map(|m| vec![cell(m, "name"), cell(m, "task"), cell(m, "phase")])
        .collect();
    let mut out = render_table(&["NAME", "TASK", "PHASE"], &rows);
    out.push_str(&rr3_count_note(result, "denied_publish"));
    out.push_str(&rr3_count_note(result, "fan_dropped"));
    out.push_str(&rr3_count_note(result, "fan_write_timeout"));
    out.push_str(&rr3_count_note(result, "beat_rejected"));
    out.push_str(&rr3_text_note(result, "log_sink"));
    out.push_str(&rr3_text_note(result, "log_sink_path"));
    out.push_str(&rr3_log_write_note(result));
    out.push_str(&rr3_text_note(result, "ctr_store"));
    out.push_str(&rr3_count_note(result, "ctr_store_fails"));
    out.push_str(&rr3_ctr_err_note(result));
    // 欠账三格（批1212）：这一行回答"现在欠着什么"——计划 / 活 / 待启与周期摘要行同名
    // 同义。手上有总线的人不必再翻日志才能知道有没有待启的重启。
    out.push_str(&rr3_count_note(result, "sup_jobs"));
    out.push_str(&rr3_count_note(result, "sup_alive"));
    out.push_str(&rr3_count_note(result, "sup_due"));
    out.push_str(&rr3_boot_note(result));
    Ok(out)
}

/// `result` 与其 `modules` 数组（缺件逐级点名）。
fn rr3_ctl_modules(envelope: &Value) -> Result<(&Value, &[Value]), String> {
    let result = rr3_ctl_result(envelope)?;
    Ok((result, rr3_modules_of(result)?))
}

/// `result.modules` 数组切片（缺件点名）。
fn rr3_modules_of(result: &Value) -> Result<&[Value], String> {
    let Some(modules) = result
        .get("modules")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Err("应答缺 result.modules".to_string());
    };
    Ok(modules)
}

/// 应答 `result`（缺件点名）。
pub(super) fn rr3_ctl_result(envelope: &Value) -> Result<&Value, String> {
    let Some(result) = envelope.get("result") else {
        return Err("应答缺 result".to_string());
    };
    Ok(result)
}

/// 计数字段附加行（`denied_publish` / `fan_dropped`；缺字段不渲染）。
fn rr3_count_note(result: &Value, key: &str) -> String {
    result
        .get(key)
        .and_then(Value::as_u64)
        .map_or(String::new(), |n| format!("{key} = {n}\n"))
}

/// 文本字段附加行（`log_sink`：on/off/dead；缺字段不渲染）。
fn rr3_text_note(result: &Value, key: &str) -> String {
    result
        .get(key)
        .and_then(Value::as_str)
        .map_or(String::new(), |s| format!("{key} = {s}\n"))
}

/// 落盘写阻塞窗一行（`log_sink_max_us` / `log_sink_slow` 两字段成对出现；
/// 缺任一不渲染，不拿半截数冒充）。
fn rr3_log_write_note(result: &Value) -> String {
    let max = result.get("log_sink_max_us").and_then(Value::as_u64);
    let slow = result.get("log_sink_slow").and_then(Value::as_u64);
    match (max, slow) {
        (Some(a), Some(b)) => format!("log_write = max_us={a} slow={b}\n"),
        _ => String::new(),
    }
}

/// 计数落盘最近错误一行（批610）：只有失败记录在场才渲染——成功期不留噪声；
/// "已确认无失败"由上一行 `ctr_store_fails = 0` 显式给出，两者不混写。
fn rr3_ctr_err_note(result: &Value) -> String {
    result
        .get("ctr_store_err")
        .and_then(Value::as_str)
        .map_or(String::new(), |s| format!("ctr_store_err = {s}\n"))
}

/// 装配摘要行（`boot`）：字符串原样一行；`null`/缺字段渲染 `?`——远程诊断最先要
/// 的上下文就是这台机器装的是什么，缺失也要显式可见（不静默省行）。
fn rr3_boot_note(result: &Value) -> String {
    match result.get("boot").and_then(Value::as_str) {
        Some(s) => format!("boot = {s}\n"),
        None => "boot = ?\n".to_string(),
    }
}

pub(super) fn format_health(envelope: &Value) -> Result<String, String> {
    let (result, modules) = rr3_ctl_modules(envelope)?;
    let rows: Vec<Vec<String>> = modules
        .iter()
        .map(|m| {
            vec![
                cell(m, "name"),
                cell(m, "task"),
                cell(m, "phase"),
                cell(m, "heartbeat_ms"),
                cell(m, "watchdog_ms"),
                cell(m, "since_beat_ms"),
                cell(m, "beat_peak_ms"),
                cell(m, "boot_ms"),
                cell(m, "fan_dropped"),
                cell(m, "crash_streak"),
                cell_bool(m, "restart_exhausted"),
            ]
        })
        .collect();
    let table = render_table(
        &[
            "NAME",
            "TASK",
            "PHASE",
            "HB_MS",
            "WD_MS",
            "SINCE_BEAT_MS",
            "PEAK_MS",
            "BOOT_MS",
            "FAN_DROP",
            "CRASH",
            "EXHAUSTED",
        ],
        &rows,
    );
    // 表尾两列是运行级终态：表内逐模块看"谁耗尽"，表尾一眼看"整体是否已降级"。
    let over = result
        .get("watchdog_overruns")
        .and_then(Value::as_u64)
        .map_or("?".to_string(), |n| n.to_string());
    let exhausted = result
        .get("restart_exhausted")
        .and_then(Value::as_array)
        .map_or("?".to_string(), |a| a.len().to_string());
    Ok(format!(
        "{table}\nrestart_exhausted={exhausted} watchdog_overruns={over}"
    ))
}

pub(super) fn format_logs(envelope: &Value) -> Result<String, String> {
    let Some(lines) = envelope
        .get("result")
        .and_then(|r| r.get("lines"))
        .and_then(Value::as_array)
    else {
        return Err("应答缺 result.lines".to_string());
    };
    // 来源行（批1210）：这一路读的是 rrd **内存环**（容量见装配单，重启后早期行不在），
    // 与 `logs --file/--unit` 的落盘面是两种东西。不标来源时，读的人分不清"日志被环
    // 截断"与"本来就没有这几行"——第一行就把口径说清。
    Ok(format!(
        "来源：rrd 内存环（容量见装配单，重启后早期行不在；落盘面用 logs --file）\n{}",
        rr3_logs_body(lines)
    ))
}

/// 日志行体：空环给固定文案，否则逐行拼接。
fn rr3_logs_body(lines: &[Value]) -> String {
    if lines.is_empty() {
        return "（rrd 日志环为空）".to_string();
    }
    rr3_logs_text(lines)
}

/// 日志行逐行拼接（非字符串项以 `?` 占位）。
fn rr3_logs_text(lines: &[Value]) -> String {
    let mut out = String::new();
    for l in lines {
        out.push_str(l.as_str().unwrap_or("?"));
        out.push('\n');
    }
    out
}

/// `counters` 运维计数读面（0.0.4 批B append，与 health 分开）：health 是心跳
/// 健康语义，counters 是业务运维账。全表键 = `模块名/键`（模块自报归并）或
/// rrd 自有键（如 `boots`，无前缀）——渲染按模块名前缀分组成人读表，
/// 自有键归 `rrd` 组；空表打"无计数"。
pub(super) fn format_counters(envelope: &Value) -> Result<String, String> {
    let counters = rr3_counters_of(envelope)?;
    if counters.is_empty() {
        return Ok("（无计数）".to_string());
    }
    let rows = rr3_counter_rows(counters)?;
    Ok(render_table(&["MODULE", "KEY", "VALUE"], &rows))
}

/// `result.counters` 对象（缺件点名）。
fn rr3_counters_of(envelope: &Value) -> Result<&serde_json::Map<String, Value>, String> {
    let Some(counters) = envelope
        .get("result")
        .and_then(|r| r.get("counters"))
        .and_then(Value::as_object)
    else {
        return Err("应答缺 result.counters".to_string());
    };
    Ok(counters)
}

/// 全表键拆成 `(模块, 键, 计数)` 并按模块/键序定渲染序。
fn rr3_counter_rows(counters: &serde_json::Map<String, Value>) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<(String, String, u64)> = Vec::with_capacity(counters.len());
    for (k, v) in counters {
        rows.push(rr3_counter_row(k, v)?);
    }
    // 不依赖 JSON 对象的迭代序（serde_json feature 可换底层 Map）：显式排序定渲染
    rows.sort();
    Ok(rows
        .into_iter()
        .map(|(m, k, n)| vec![m, k, n.to_string()])
        .collect())
}

/// 单条计数：值必须 u64；键按首个 `/` 拆模块前缀，无前缀归 `rrd` 组。
fn rr3_counter_row(k: &str, v: &Value) -> Result<(String, String, u64), String> {
    let Some(n) = v.as_u64() else {
        return Err(format!("计数 {k} 的值不是 u64: {v}"));
    };
    let (module, key) = match k.split_once('/') {
        Some((m, rest)) => (m.to_string(), rest.to_string()),
        None => ("rrd".to_string(), k.to_string()),
    };
    Ok((module, key, n))
}

/// `reboot` 系统重启（0.0.4 批C append）：CLI 不加本地门（见模块头注释），
/// rrd 执行面已解锁时回执 `{"reboot": true}`，这里只渲染一行确认。
pub(super) fn format_reboot(envelope: &Value) -> Result<String, String> {
    let result = rr3_ctl_result(envelope)?;
    if result.get("reboot").and_then(Value::as_bool) == Some(true) {
        return Ok("系统重启已发起（rrd 侧重启命令已执行）".to_string());
    }
    Err("reboot 应答缺 result.reboot 或非 true".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cfg_requires_drift() {
        let ok = json!({"result": {"available": true, "entries": [], "profile": "p", "drift": 2}});
        assert!(format_cfg(&ok).unwrap().contains("漂移=2"));
        let missing = json!({"result": {"available": true, "entries": [], "profile": "p"}});
        assert!(format_cfg(&missing).unwrap_err().contains("result.drift"));
        let wrong =
            json!({"result": {"available": true, "entries": [], "profile": "p", "drift": "2"}});
        assert!(format_cfg(&wrong).unwrap_err().contains("result.drift"));
    }
}
