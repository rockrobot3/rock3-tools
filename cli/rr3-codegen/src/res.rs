// SPDX-License-Identifier: Apache-2.0
//! 固件资源预算常量表生成（U26）：从 `firmware-matrix.toml` 的线程栈/固定缓冲分项
//! 生成板侧 `src/res_gen.rs`（常量 + 编译期超限断言）；矩阵内部矛盾在生成期 fail-closed。

use std::path::Path;

use toml::Value;

pub(crate) const OUT: &str = "rock3-tools/firmware/esp32-periph-base/src/res_gen.rs";
const MATRIX: &str = "rock3-contracts/deploy/firmware-matrix.toml";
const NUM_KEYS: [&str; 4] = [
    "max_threads",
    "stack_budget_bytes",
    "audio_buffer_bytes",
    "net_buffer_bytes",
];

struct Row {
    name: String,
    gate: String,
    bytes: usize,
}

struct Buf {
    name: String,
    gate: String,
    audio: bool,
    bytes: usize,
}

struct Cell {
    target: String,
    min_heap: usize,
    max_threads: usize,
    stack_cap: usize,
    audio_cap: usize,
    net_cap: usize,
    rows: Vec<Row>,
    bufs: Vec<Buf>,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn to_usize(v: Option<&Value>) -> Option<usize> {
    v.and_then(Value::as_integer)
        .and_then(|i| usize::try_from(i).ok())
}

fn str_arr(v: Option<&Value>, errs: &mut Vec<String>, tag: &str) -> Vec<String> {
    let Some(a) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(a.len());
    for (i, item) in a.iter().enumerate() {
        match item.as_str() {
            Some(s) => out.push(s.to_string()),
            None => errs.push(format!("{tag} allowed_features[{i}] 必须是字符串")),
        }
    }
    out
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn gate_ok(gate: &str, allowed: &[String]) -> bool {
    gate == "always"
        || (gate == "http" && allowed.iter().any(|x| x == "no-http"))
        || allowed.iter().any(|x| x == gate)
}

fn read_rows(cell: &Value, allowed: &[String], errs: &mut Vec<String>, tag: &str) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for item in cell
        .get("threads")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = text(item, "name");
        let gate = text(item, "gate");
        let bytes = to_usize(item.get("stack_bytes")).unwrap_or(0);
        let dup = out.iter().any(|r| r.name == name);
        if !name_ok(&name) || bytes == 0 || !gate_ok(&gate, allowed) || dup {
            errs.push(format!(
                "{tag} thread 非法/重复/门越界: name={name:?} gate={gate:?} stack={bytes}"
            ));
            continue;
        }
        out.push(Row { name, gate, bytes });
    }
    out
}

fn buf_bad(item: &Value, name: &str, gate: &str, allowed: &[String], dup: bool) -> bool {
    let kind = text(item, "kind");
    !name_ok(name)
        || !matches!(kind.as_str(), "audio" | "net")
        || to_usize(item.get("bytes")).unwrap_or(0) == 0
        || !gate_ok(gate, allowed)
        || dup
}

fn read_bufs(cell: &Value, allowed: &[String], errs: &mut Vec<String>, tag: &str) -> Vec<Buf> {
    let mut out: Vec<Buf> = Vec::new();
    for item in cell
        .get("buffers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = text(item, "name");
        let gate = text(item, "gate");
        let dup = out.iter().any(|b| b.name == name);
        if buf_bad(item, &name, &gate, allowed, dup) {
            errs.push(format!("{tag} buffer 非法/重复/门越界: {item}"));
            continue;
        }
        out.push(Buf {
            name,
            gate,
            audio: text(item, "kind") == "audio",
            bytes: to_usize(item.get("bytes")).unwrap_or(0),
        });
    }
    out
}

fn res_nums(cell: &Value, tag: &str, errs: &mut Vec<String>) -> Option<[usize; 4]> {
    let mut out = [0usize; 4];
    let mut ok = true;
    for (i, key) in NUM_KEYS.iter().enumerate() {
        if let Some(v) = to_usize(cell.get(*key)) {
            out[i] = v;
        } else {
            errs.push(format!("{tag} 缺/非法资源预算字段 {key}（非负整数）"));
            ok = false;
        }
    }
    ok.then_some(out)
}

fn sum_bytes(rows: &[Row]) -> u128 {
    rows.iter().map(|r| r.bytes as u128).sum()
}

fn sum_bufs(bufs: &[Buf], audio: bool) -> u128 {
    bufs.iter()
        .filter(|b| b.audio == audio)
        .map(|b| b.bytes as u128)
        .sum()
}

fn cap_errs(c: &Cell, errs: &mut Vec<String>) {
    let tag = &c.target;
    if (c.rows.len() as u128) > c.max_threads as u128 {
        errs.push(format!(
            "{tag} 线程数 {} 超 max_threads={}",
            c.rows.len(),
            c.max_threads
        ));
    }
    if sum_bytes(&c.rows) > c.stack_cap as u128 {
        errs.push(format!(
            "{tag} 线程栈合计 {} 超 stack_budget_bytes={}（新增线程须显式抬升矩阵上限）",
            sum_bytes(&c.rows),
            c.stack_cap
        ));
    }
    if sum_bufs(&c.bufs, true) > c.audio_cap as u128 {
        errs.push(format!(
            "{tag} 音频缓冲合计 {} 超 audio_buffer_bytes={}",
            sum_bufs(&c.bufs, true),
            c.audio_cap
        ));
    }
    if sum_bufs(&c.bufs, false) > c.net_cap as u128 {
        errs.push(format!(
            "{tag} 网络缓冲合计 {} 超 net_buffer_bytes={}",
            sum_bufs(&c.bufs, false),
            c.net_cap
        ));
    }
}

fn host_errs(c: &Cell, errs: &mut Vec<String>) {
    let caps = [
        ("max_threads", c.max_threads),
        ("stack_budget_bytes", c.stack_cap),
        ("audio_buffer_bytes", c.audio_cap),
        ("net_buffer_bytes", c.net_cap),
    ];
    for (key, val) in caps {
        if val != 0 {
            errs.push(format!(
                "{} 为 host 格，{key} 须为 0（实际 {val}）",
                c.target
            ));
        }
    }
    if !c.rows.is_empty() || !c.bufs.is_empty() {
        errs.push(format!("{} 为 host 格，threads/buffers 须为空表", c.target));
    }
}

fn res_ok(c: &Cell, role: &str, errs: &mut Vec<String>) {
    if role == "host" {
        host_errs(c, errs);
        return;
    }
    let floor = c
        .stack_cap
        .min(c.audio_cap)
        .min(c.net_cap)
        .min(c.max_threads);
    if floor == 0 || c.rows.is_empty() || c.bufs.is_empty() {
        errs.push(format!(
            "{} 固件资源分项为空/零值（threads/buffers/预算均须非空）",
            c.target
        ));
    }
    cap_errs(c, errs);
}

fn read_cell(cell: &Value, errs: &mut Vec<String>) -> Option<Cell> {
    let target = text(cell, "target");
    let tag = format!("矩阵格 {target}");
    let Some(min_heap) = to_usize(cell.get("min_free_heap_bytes")).filter(|v| *v > 0) else {
        errs.push(format!("{tag} 缺/非法 min_free_heap_bytes"));
        return None;
    };
    let nums = res_nums(cell, &tag, errs)?;
    let allowed = str_arr(cell.get("allowed_features"), errs, &tag);
    let rows = read_rows(cell, &allowed, errs, &tag);
    let bufs = read_bufs(cell, &allowed, errs, &tag);
    let c = Cell {
        target,
        min_heap,
        max_threads: nums[0],
        stack_cap: nums[1],
        audio_cap: nums[2],
        net_cap: nums[3],
        rows,
        bufs,
    };
    res_ok(&c, &text(cell, "role"), errs);
    Some(c)
}

fn chip_feat(target: &str) -> Option<&'static str> {
    if target == "esp32-classic" {
        return Some("esp32");
    }
    if target == "esp32-s3" {
        return Some("esp32s3");
    }
    None
}

fn gate_cond(gate: &str) -> Option<String> {
    if gate == "always" {
        return None;
    }
    if gate == "http" {
        return Some("cfg!(not(feature = \"no-http\"))".to_string());
    }
    Some(format!("cfg!(feature = \"{gate}\")"))
}

fn emit_stmt(gate: &str, lines: &[String], out: &mut String) {
    let Some(cond) = gate_cond(gate) else {
        for line in lines {
            out.push_str(&format!("    {line}\n"));
        }
        return;
    };
    out.push_str(&format!("    if {cond} {{\n"));
    for line in lines {
        out.push_str(&format!("        {line}\n"));
    }
    out.push_str("    }\n");
}

fn emit_check(c: &Cell, feat: &str, out: &mut String) {
    out.push_str(&format!("#[cfg(feature = \"{feat}\")]\nconst _: () = {{\n"));
    out.push_str("    let mut n = 0usize;\n    let mut st = 0usize;\n");
    for r in &c.rows {
        let lines = [
            "n += 1;".to_string(),
            format!("st += RR3_ST_{};", r.name.to_uppercase()),
        ];
        emit_stmt(&r.gate, &lines, out);
    }
    out.push_str("    assert!(n <= RR3_RES_MAX_THREADS, \"活动线程数超矩阵预算\");\n");
    out.push_str("    assert!(st <= RR3_RES_STACK_BUDGET, \"活动线程栈超矩阵预算\");\n");
    out.push_str("    let mut ab = 0usize;\n    let mut nb = 0usize;\n");
    for b in &c.bufs {
        let var = if b.audio { "ab" } else { "nb" };
        let lines = [format!("{var} += RR3_BUF_{};", b.name.to_uppercase())];
        emit_stmt(&b.gate, &lines, out);
    }
    out.push_str("    assert!(ab <= RR3_RES_AUDIO_BUDGET, \"活动音频缓冲超矩阵预算\");\n");
    out.push_str("    assert!(nb <= RR3_RES_NET_BUDGET, \"活动网络缓冲超矩阵预算\");\n};\n\n");
}

fn emit_cell(c: &Cell, feat: &str, out: &mut String) {
    let attr = format!("#[cfg(feature = \"{feat}\")]\n");
    let nums = [
        ("RR3_RES_MIN_FREE_HEAP", c.min_heap),
        ("RR3_RES_MAX_THREADS", c.max_threads),
        ("RR3_RES_STACK_BUDGET", c.stack_cap),
        ("RR3_RES_AUDIO_BUDGET", c.audio_cap),
        ("RR3_RES_NET_BUDGET", c.net_cap),
    ];
    for (name, val) in nums {
        out.push_str(&format!("{attr}pub(crate) const {name}: usize = {val};\n"));
    }
    for r in &c.rows {
        out.push_str(&format!(
            "{attr}pub(crate) const RR3_ST_{}: usize = {};\n",
            r.name.to_uppercase(),
            r.bytes
        ));
    }
    for b in &c.bufs {
        out.push_str(&format!(
            "{attr}pub(crate) const RR3_BUF_{}: usize = {};\n",
            b.name.to_uppercase(),
            b.bytes
        ));
    }
    out.push('\n');
    emit_check(c, feat, out);
}

fn res_text(cells: &[Cell]) -> String {
    let mut out = String::from(
        "// SPDX-License-Identifier: Apache-2.0\n\
         // @generated by rock3-tools/cli/rr3-codegen from rock3-contracts/deploy/firmware-matrix.toml — DO NOT EDIT\n\
         // 固件资源预算单一真源投影（U26）：线程栈/固定缓冲/堆门常量与编译期超限断言。\n\n",
    );
    for c in cells {
        if let Some(feat) = chip_feat(&c.target) {
            emit_cell(c, feat, &mut out);
        }
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

fn both_chips(cells: &[Cell], errs: &mut Vec<String>) {
    for need in ["esp32-classic", "esp32-s3"] {
        if !cells.iter().any(|c| c.target == need) {
            errs.push(format!("firmware-matrix 缺目标格 {need}（资源预算无真值）"));
        }
    }
}

/// 资源预算表（线程栈/固定缓冲/堆门）：从矩阵生成 `res_gen.rs`，超限即错。
pub(crate) fn rr3_res_gen(root: &Path, errs: &mut Vec<String>) -> String {
    let raw = crate::rr3_read(root, MATRIX);
    let doc: Value = match raw.parse() {
        Ok(v) => v,
        Err(e) => {
            errs.push(format!("{MATRIX} 解析失败（资源预算）: {e}"));
            return String::new();
        }
    };
    let cells: Vec<Cell> = doc
        .get("cell")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| read_cell(c, errs))
        .collect();
    both_chips(&cells, errs);
    res_text(&cells)
}

#[cfg(test)]
mod tests;
