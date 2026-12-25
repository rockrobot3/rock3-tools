// SPDX-License-Identifier: Apache-2.0
//! 扫码事件落本地 JSONL 缓存：SN/动作先按工位配置校验，再原子追加并落盘。

use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};

use crate::args::{rr3_err, rr3_now, Rr3Err};
use crate::station::Station;

pub(crate) fn rr3_sn_ok(sn: &str) -> bool {
    (4..=32).contains(&sn.len()) & sn.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'0'..=b'9'))
}

pub(crate) fn rr3_code_ok(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
}

pub(crate) fn rr3_line_has(path: &str, key: &str, val: &str) -> Result<bool, Rr3Err> {
    if !Path::new(path).exists() {
        return Ok(false);
    }
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取记录失败 {path}: {e}")))?;
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Err(rr3_err("config", format!("记录第 {} 行损坏", i + 1)));
        };
        if v[key] == val {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn rr3_append_line(path: &str, line: &str) -> Result<(), Rr3Err> {
    let p = Path::new(path);
    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| rr3_err("io", format!("创建记录目录失败 {path}: {e}")))?;
    }
    let mut opt = std::fs::OpenOptions::new();
    opt.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut f = opt.open(p).map_err(|e| {
        rr3_err(
            "io",
            format!(
                "打开记录文件失败 {path}: {e}（不是普通文件或为符号链接均拒，防追加写穿/FIFO 阻塞）"
            ),
        )
    })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(rr3_err(
            "io",
            format!("{path} 不是普通文件（拒绝打开，防 FIFO/设备阻塞）"),
        ));
    }
    let mut buf = Vec::with_capacity(line.len() + 1);
    buf.extend_from_slice(line.as_bytes());
    buf.push(b'\n');
    f.write_all(&buf)
        .and_then(|_| f.sync_all())
        .map_err(|e| rr3_err("io", format!("写记录失败 {path}: {e}")))
}

fn rr3_scan_seen(path: &str, sn: &str, action: &str) -> Result<bool, Rr3Err> {
    if !Path::new(path).exists() {
        return Ok(false);
    }
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取扫码缓存失败 {path}: {e}")))?;
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Err(rr3_err("config", format!("扫码缓存第 {} 行损坏", i + 1)));
        };
        if (v["sn"] == sn) & (v["action"] == action) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 追加一条扫码事件；SN 形制、工位允许动作与防重任一不符即拒写。
pub fn rr3_scan_append(
    st: &Station,
    sn: &str,
    action: &str,
    ledger: &str,
) -> Result<String, Rr3Err> {
    if !rr3_sn_ok(sn) {
        return Err(rr3_err("usage", "SN 形制非法（大写字母数字 4-32）"));
    }
    if !st.actions.iter().any(|a| a == action) {
        return Err(rr3_err(
            "usage",
            format!("工位 {} 不允许动作 {action}", st.id),
        ));
    }
    let _lk = crate::fleet::rr3_ledger_lock(ledger)?;
    if rr3_scan_seen(ledger, sn, action)? {
        return Err(rr3_err(
            "usage",
            format!("重复扫码: sn={sn} action={action}"),
        ));
    }
    let ts = rr3_now();
    let line = json!({
        "ts": ts, "station": st.id, "sku": st.sku, "channel": st.channel,
        "sn": sn, "action": action, "result": "accepted",
    })
    .to_string();
    rr3_append_line(ledger, &line)?;
    Ok(line)
}
