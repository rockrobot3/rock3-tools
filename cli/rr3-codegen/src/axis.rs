// SPDX-License-Identifier: Apache-2.0
//! 轴行程常量表生成：真值点 `rock3-hardware/machines/axis/{esp32-mini,esp32s3-mini}-*.toml`，
//! 生成物 `rock3-tools/firmware/esp32-periph-base/src/axis_gen.rs`（共享行程）与
//! `axis_ui_gen.rs`（esp32 专属规范角映射；按 `esp32s3` feature
//! cfg 分支各自取本机档案；两机型独立单源，互不借值）。
//!
//! 生成器独立工程不依赖 rrd 装载器，只做**最小校验面**（fail-closed，坏档宁可红
//! 不生成带病副本）：平表解析＋`schema = 1`＋`pin` 文本＋`center/lo/hi` 非负整数＋
//! `lo < center < hi`＋文件名 stem 与 `pin` 末段对账（档案的消歧锚）。其余键
//! （时限/标定态等）不属板侧行程常量的生成输入，rrd 装载器才是档案全键的裁决面。

use std::fs;
use std::path::{Path, PathBuf};

use toml::Value;

/// 生成物路径（仓根相对）。
pub(crate) const OUT: &str = "rock3-tools/firmware/esp32-periph-base/src/axis_gen.rs";
/// esp32 专属规范角生成物路径（pi 不引入）。
pub(crate) const UI_OUT: &str = "rock3-tools/firmware/esp32-periph-base/src/axis_ui_gen.rs";

/// 行程档案 → axis_gen.rs + axis_ui_gen.rs 文本（坏档折进 errs，不生成带病副本）。
pub(crate) fn rr3_axis_gen(root: &Path, errs: &mut Vec<String>) -> (String, String) {
    let sets: Vec<AxisSet> = MACHINES
        .iter()
        .map(|(machine, cfg)| (*machine, *cfg, axis_travel_rows(root, machine, errs)))
        .collect();
    render_axes(&sets)
}

/// 轴档单行（档案 stem、raw lo/hi/center、规范角 raw 两端 ui_at_rlo/ui_at_rhi）。
type AxisRow = (String, u32, u32, u32, i32, i32);
/// 单机型生成集（机型名、cfg 门、轴行表）。
type AxisSet<'a> = (&'a str, &'a str, Vec<AxisRow>);

/// 板侧两机型的行程档案前缀与 cfg（classic 为 `not(feature = "esp32s3")`）。
const MACHINES: [(&str, &str); 2] = [
    ("esp32-mini", "cfg(not(feature = \"esp32s3\"))"),
    ("esp32s3-mini", "cfg(feature = \"esp32s3\")"),
];

/// 读行程档案（批N3 件五门 g）：共享目录 `rock3-hardware/machines/axis/` 中以
/// `<MACHINE>-` 前缀命名的 `.toml` 是板侧行程常量表的真值点（同目录还可能有
/// 别机档案，本生成器只吃本机前缀——按机型隔离）。
fn axis_travel_rows(root: &Path, machine: &str, errs: &mut Vec<String>) -> Vec<AxisRow> {
    let dir = root.join("rock3-hardware/machines/axis");
    let prefix = format!("{machine}-");
    let Some(entries) = axis_entries(&dir, &prefix, errs) else {
        return Vec::new();
    };
    rr3_axis_rows(entries, machine, errs)
}

/// 逐档案取行（坏档折进 errs，不短路）。
fn rr3_axis_rows(entries: Vec<PathBuf>, machine: &str, errs: &mut Vec<String>) -> Vec<AxisRow> {
    let mut rows: Vec<AxisRow> = Vec::new();
    for path in entries {
        rr3_axis_row_into(&path, machine, errs, &mut rows);
    }
    rows
}

/// 单档案落一行；坏档的逐条拒因折进 errs（不短路后续档案）。
fn rr3_axis_row_into(path: &Path, machine: &str, errs: &mut Vec<String>, rows: &mut Vec<AxisRow>) {
    match axis_row_of(path, machine) {
        Ok(row) => rows.push(row),
        Err(es) => errs.extend(es),
    }
}

/// 档案目录读面（只取 `<prefix>` 开头的本机档案）：缺席与空表各是一条独立拒因
/// （都属"行程真值点没有档案"的两种形状），缺一不可。
fn axis_entries(dir: &Path, prefix: &str, errs: &mut Vec<String>) -> Option<Vec<PathBuf>> {
    let Ok(rd) = fs::read_dir(dir) else {
        errs.push(format!(
            "{} 缺席或不可读（板侧行程真值点必须有档案）",
            dir.display()
        ));
        return None;
    };
    let Ok(ents) = rd.collect::<Result<Vec<_>, _>>() else {
        errs.push(format!(
            "{} 目录条目读取失败（拒绝生成缺件行程表）",
            dir.display()
        ));
        return None;
    };
    let mut es: Vec<PathBuf> = ents
        .into_iter()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .filter(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with(prefix))
        })
        .collect();
    es.sort();
    if es.is_empty() {
        errs.push(format!(
            "{} 无 {prefix}*.toml 档案（行程常量表拒绝生成空表——查无行程的轴在板侧 fail-closed）",
            dir.display()
        ));
        return None;
    }
    Some(es)
}

/// 单档案 → 一行 (stem, lo, hi, center, ui_at_rlo, ui_at_rhi)；不合规处逐条折
/// Err（可多条：各键各自独立校验，坏几个报几个），由调用方统一入 errs。
fn axis_row_of(path: &Path, machine: &str) -> Result<AxisRow, Vec<String>> {
    let (stem, center, lo, hi) = axis_core(path, machine)?;
    axis_window_ok(path, center, lo, hi)?;
    let (ui_rlo, ui_rhi) = axis_ui_pair(path)?;
    Ok((stem, lo, hi, center, ui_rlo, ui_rhi))
}

/// 规范角映射两键（`ui_at_rlo`/`ui_at_rhi`）：进 i16 域且两端不得相等。
fn axis_ui_pair(path: &Path) -> Result<(i32, i32), Vec<String>> {
    let v = axis_doc_of(path).map_err(|e| vec![e])?;
    let mut errs = Vec::new();
    let a = axis_ui_i32(&v, "ui_at_rlo", path, &mut errs);
    let b = axis_ui_i32(&v, "ui_at_rhi", path, &mut errs);
    if let (Some(x), Some(y)) = (a, b) {
        if x == y {
            errs.push(format!(
                "{} ui_at_rlo = ui_at_rhi = {x}（退化规范角映射）",
                path.display()
            ));
        }
    }
    if errs.is_empty() {
        Ok((a.unwrap_or(0), b.unwrap_or(0)))
    } else {
        Err(errs)
    }
}

/// 规范角端点取数：整数且在 i16 值域（越界/缺失点名）。
fn axis_ui_i32(v: &Value, key: &str, path: &Path, errs: &mut Vec<String>) -> Option<i32> {
    let n = v.get(key).and_then(Value::as_integer);
    if let Some(n) = n.filter(|n| (i64::from(i16::MIN)..=i64::from(i16::MAX)).contains(n)) {
        return Some(n as i32);
    }
    errs.push(format!("{} {key} = {n:?} 非 i16 整数", path.display()));
    None
}

/// 行程窗口自洽门：须 `lo < center < hi`。
fn axis_window_ok(path: &Path, center: u32, lo: u32, hi: u32) -> Result<(), Vec<String>> {
    if !(lo < center && center < hi) {
        return Err(vec![format!(
            "{} 行程窗口不自洽：须 lo < center < hi（{lo} < {center} < {hi}）",
            path.display()
        )]);
    }
    Ok(())
}

/// 身份、三键取数：`(stem, center, lo, hi)`；坏几个报几个。
fn axis_core(path: &Path, machine: &str) -> Result<(String, u32, u32, u32), Vec<String>> {
    let v = axis_doc_of(path).map_err(|e| vec![e])?;
    let stem = axis_ident(path, &v, machine).map_err(|e| vec![e])?;
    let (center, lo, hi) = axis_triple(&v, path)?;
    Ok((stem, center, lo, hi))
}

/// 三键并检：`center_deg`/`lo_deg`/`hi_deg` 各自独立，逐键留痕不短路（一次
/// 运行把同一档案的坏键全报出来，省掉"改一个键再跑一次"的往返）。
fn axis_triple(v: &Value, path: &Path) -> Result<(u32, u32, u32), Vec<String>> {
    let (vals, errs) = axis_collect(v, path);
    if errs.is_empty() {
        Ok((vals[0], vals[1], vals[2]))
    } else {
        Err(errs)
    }
}

/// 三键逐把取数：各自独立留痕，不短路。
fn axis_collect(v: &Value, path: &Path) -> ([u32; 3], Vec<String>) {
    let keys = ["center_deg", "lo_deg", "hi_deg"];
    let mut vals = [0u32; 3];
    let mut errs: Vec<String> = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        match axis_u32(v, key, path) {
            Ok(n) => vals[i] = n,
            Err(e) => errs.push(e),
        }
    }
    (vals, errs)
}

/// 档案装载面：读文本 → 解析 → schema 钉 1（档案 schema 升版 = 装载器与
/// 生成器同批，此处显式拒绝旧版）。
fn axis_doc_of(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读 {} 失败: {e}", path.display()))?;
    let v: Value =
        toml::from_str(&text).map_err(|e| format!("{} 解析失败: {e}", path.display()))?;
    rr3_axis_schema(v, path)
}

/// schema 钉 1（旧版显式拒收）。
fn rr3_axis_schema(v: Value, path: &Path) -> Result<Value, String> {
    let schema = v.get("schema").and_then(Value::as_integer);
    if schema == Some(1) {
        return Ok(v);
    }
    Err(format!(
        "{} schema = {schema:?} ≠ 1（升版须同批改生成器）",
        path.display()
    ))
}

/// 档案身份面：`pin` 非空且其末段必须等于文件名去掉 `<MACHINE>-` 前缀后的
/// instance——instance 是档案的消歧锚，两者不一致说明档案被改名却没改 pin。
fn axis_ident(path: &Path, v: &Value, machine: &str) -> Result<String, String> {
    let stem = rr3_file_stem(path)?;
    let instance = stem
        .strip_prefix(&format!("{machine}-"))
        .unwrap_or(&stem)
        .to_string();
    let pin = rr3_pin_of(path, v)?;
    let tail = pin.rsplit('.').next().unwrap_or(pin);
    if tail != instance {
        return Err(format!(
            "{} 文件名 {:?} 与 pin 末段 {:?} 不对账——instance 是档案的消歧锚",
            path.display(),
            stem,
            tail
        ));
    }
    if !axis_name_ok(&instance) {
        return Err(format!(
            "{} instance {:?} 非 [a-z0-9_]+（生成常量 RR3_AXIS_<大写> 须合法 Rust 标识符）",
            path.display(),
            instance
        ));
    }
    Ok(instance)
}

/// instance 须为 `[a-z0-9_]+`：生成侧直接拼 `RR3_AXIS_<大写>` 与 match 字符串，
/// 带 `-`/非 ASCII 会产出不可编译的 Rust。
fn axis_name_ok(instance: &str) -> bool {
    !instance.is_empty()
        & instance
            .bytes()
            .all(|b| b.is_ascii_lowercase() | b.is_ascii_digit() | (b == b'_'))
}

/// 档案文件名 stem（不可读即点名）。
fn rr3_file_stem(path: &Path) -> Result<String, String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .ok_or_else(|| format!("{} 文件名不可读", path.display()))
}

/// `pin` 须非空文本（外键对账锚）。
fn rr3_pin_of<'a>(path: &Path, v: &'a Value) -> Result<&'a str, String> {
    match v.get("pin").and_then(Value::as_str) {
        Some(p) if !p.is_empty() => Ok(p),
        other => Err(format!(
            "{} pin = {other:?} 非非空文本（外键对账锚）",
            path.display()
        )),
    }
}

/// 三键取数：非负整数且在 u32 值域内，越界与类型不对同一句点名。
fn axis_u32(v: &Value, key: &str, path: &Path) -> Result<u32, String> {
    let n = v.get(key).and_then(Value::as_integer);
    if let Some(n) = n.filter(|n| (0..=u32::MAX as i64).contains(n)) {
        return Ok(n as u32);
    }
    Err(format!("{} {key} = {n:?} 非非负整数", path.display()))
}

/// 规范角中位：按与 `Rr3ActProfile::rr3_act_ui_of_raw` 相同的线性取整公式从
/// 档案 raw 中位与规范角两端算出（单一公式，两处同值）。
fn axis_ui_center(lo: u32, hi: u32, center: u32, ui_rlo: i32, ui_rhi: i32) -> i32 {
    let den = i64::from(hi) - i64::from(lo);
    if den == 0 {
        return ui_rlo;
    }
    let num = (i64::from(center) - i64::from(lo)) * (i64::from(ui_rhi) - i64::from(ui_rlo));
    let q = if num >= 0 {
        (num + den / 2) / den
    } else {
        -((-num + den / 2) / den)
    };
    (i64::from(ui_rlo) + q) as i32
}

/// 生成 axis_gen.rs（共享行程）与 axis_ui_gen.rs（esp32 专属规范角）文本：
/// `RR3_AXIS_<INSTANCE>` raw 三元组（lo, hi, center）+ `rr3_axis_travel`，
/// 以及 `RR3_AXIS_UI_<INSTANCE>` 规范角三元组（ui_at_rlo, ui_at_rhi, ui_center）
/// + `rr3_axis_ui`；两机型各一组常量/臂，以 `esp32s3` feature cfg 互斥选择。
fn render_axes(sets: &[AxisSet]) -> (String, String) {
    let mut consts: Vec<String> = Vec::new();
    let mut arms: Vec<String> = Vec::new();
    let mut ui_consts: Vec<String> = Vec::new();
    let mut ui_arms: Vec<String> = Vec::new();
    for (machine, cfg, axes) in sets {
        for (name, lo, hi, center, ui_rlo, ui_rhi) in axes {
            let ui_mid = axis_ui_center(*lo, *hi, *center, *ui_rlo, *ui_rhi);
            consts.push(format!(
                "/// 轴 {name} 行程真值三元组（lo, hi, center）——{machine} 档案\n\
                 /// rock3-hardware/machines/axis/{machine}-{name}.toml 的三键投影。\n\
                 #[{cfg}]\n\
                 pub(crate) const RR3_AXIS_{0}: (u32, u32, u32) = ({1}, {2}, {3});\n",
                name.to_uppercase(),
                lo,
                hi,
                center
            ));
            arms.push(format!(
                "        #[{cfg}]\n\
                 \x20       \"{name}\" => Some(RR3_AXIS_{}),\n",
                name.to_uppercase()
            ));
            ui_consts.push(format!(
                "/// 轴 {name} 规范角映射（ui_at_rlo, ui_at_rhi, ui_center）——{machine} 档案\n\
                 /// 的规范角投影（raw 两端对应逻辑角 + 中位换算）。\n\
                 #[{cfg}]\n\
                 pub(crate) const RR3_AXIS_UI_{0}: (i32, i32, i32) = ({1}, {2}, {3});\n",
                name.to_uppercase(),
                ui_rlo,
                ui_rhi,
                ui_mid
            ));
            ui_arms.push(format!(
                "        #[{cfg}]\n\
                 \x20       \"{name}\" => Some(RR3_AXIS_UI_{}),\n",
                name.to_uppercase()
            ));
        }
    }
    arms.push("        _ => None,\n".to_string());
    ui_arms.push("        _ => None,\n".to_string());
    let head = "// SPDX-License-Identifier: Apache-2.0\n\
         // @generated by rock3-tools/cli/rr3-codegen —— DO NOT EDIT（手改必被门 f 拟 ⑨-d 重跑 diff 抓红）。\n\
         // 真值点：rock3-hardware/machines/axis/esp32-mini-*.toml（classic）与\n\
         // esp32s3-mini-*.toml（S3）；按 `esp32s3` feature cfg 互斥取本机档案\n\
         // （instance 与 pin 末段对账、lo<center<hi、规范角两端不相等 fail-closed）。\n\
         // 批N3 件五门 g 收敛：行程唯一真值点在档案——板侧读本表，改行程只改档案\n\
         // 并重跑生成器（rrd 装配注入与板侧本表同源同值）。\n\
         //（include! 进 servo 机制件条目流，头注用普通注释——inner doc 在 item 后不合法。）\n\n";
    let core = format!(
        "{head}{}\n\
         /// 按轴名查本机行程（板侧 fail-closed：查无此轴回 None，调用方显式红，\n\
         /// 不猜缺省——行程缺真相就拒，不静默收窄或放行）。\n\
         pub(crate) fn rr3_axis_travel(name: &str) -> Option<(u32, u32, u32)> {{\n\
         \x20   match name {{\n{}\
         \x20   }}\n\
         }}\n",
        consts.join(""),
        arms.join("")
    );
    let ui = format!(
        "{head}{}\n\
         /// 按轴名查本机规范角映射（ui_at_rlo, ui_at_rhi, ui_center；查无回 None）。\n\
         pub(crate) fn rr3_axis_ui(name: &str) -> Option<(i32, i32, i32)> {{\n\
         \x20   match name {{\n{}\
         \x20   }}\n\
         }}\n",
        ui_consts.join(""),
        ui_arms.join("")
    );
    (core, ui)
}

#[cfg(test)]
#[path = "axis/tests.rs"]
mod tests;
