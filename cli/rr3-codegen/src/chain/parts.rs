// SPDX-License-Identifier: Apache-2.0
//! chain-contract TOML 取值与生成片段辅助。

use toml::Value;

pub(super) fn rr3_sec<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(v)
}

pub(super) fn rr3_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

pub(super) fn rr3_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key)
        .and_then(Value::as_integer)
        .and_then(|i| u64::try_from(i).ok())
}

pub(super) fn rr3_bool(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

pub(super) fn rr3_strs(v: &Value, key: &str) -> Result<Vec<String>, String> {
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

pub(super) fn rr3_tables<'a>(v: &'a Value, key: &str) -> Result<Vec<&'a Value>, String> {
    let Some(arr) = v.get(key).and_then(Value::as_array) else {
        return Err(format!("缺数组 {key}"));
    };
    if arr.iter().any(|x| !x.is_table()) {
        return Err(format!("{key} 含非表项"));
    }
    Ok(arr.iter().collect())
}

pub(super) fn rr3_strs_sec(
    doc: &Value,
    sec: &str,
    key: &str,
    errs: &mut Vec<String>,
) -> Vec<String> {
    rr3_strs(rr3_sec(doc, sec), key).unwrap_or_else(|e| {
        errs.push(format!("chain-contract [{sec}].{key}: {e}"));
        Vec::new()
    })
}

pub(super) fn rr3_tables_sec<'a>(
    doc: &'a Value,
    key: &str,
    errs: &mut Vec<String>,
) -> Vec<&'a Value> {
    rr3_tables(doc, key).unwrap_or_else(|e| {
        errs.push(format!("chain-contract [[{key}]]: {e}"));
        Vec::new()
    })
}

pub(super) fn rr3_unique(list: &[String], tag: &str, errs: &mut Vec<String>) {
    for (i, s) in list.iter().enumerate() {
        if list[..i].iter().any(|x| x == s) {
            errs.push(format!("{tag} 重复: {s}"));
        }
    }
}

pub(super) fn rr3_emit_arr(name: &str, vals: &[String]) -> String {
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
