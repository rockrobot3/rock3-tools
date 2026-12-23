// SPDX-License-Identifier: Apache-2.0
//! 参数解析与命令分派：标志按 `--flag value` 取值，缺值即用法错误。

use serde_json::json;

use crate::scan;
use crate::station::{self, Station};

#[derive(Debug)]
pub struct Rr3Err {
    pub code: &'static str,
    pub msg: String,
}

pub fn rr3_err(code: &'static str, msg: impl Into<String>) -> Rr3Err {
    Rr3Err {
        code,
        msg: msg.into(),
    }
}

/// 取 `--flag` 后的值；缺值即用法错误。
fn rr3_req<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    argv.iter()
        .position(|a| a == flag)
        .and_then(|i| argv.get(i + 1))
        .map(String::as_str)
}

fn rr3_load(argv: &[String]) -> Result<Station, Rr3Err> {
    let Some(path) = rr3_req(argv, "--config") else {
        return Err(rr3_err("usage", "缺少 --config"));
    };
    let text = std::fs::read_to_string(path)
        .map_err(|e| rr3_err("io", format!("读取工位配置失败 {path}: {e}")))?;
    station::rr3_station_parse(&text)
}

fn rr3_station_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let st = rr3_load(argv)?;
    Ok(if argv.iter().any(|a| a == "--json") {
        json!({
            "ok": true, "command": "station", "schema": "rock3.station.v1",
            "station": st.id, "sku": st.sku, "channel": st.channel,
            "allowed_actions": st.actions, "test_limits_profile": st.limits,
            "network_policy": st.net, "role": st.role,
        })
        .to_string()
    } else {
        format!(
            "工位 PASS: station={} sku={} channel={} role={} actions={} limits={} net={}",
            st.id,
            st.sku,
            st.channel,
            st.role,
            st.actions.join(","),
            st.limits,
            st.net
        )
    })
}

fn rr3_scan_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let st = rr3_load(argv)?;
    let Some(sn) = rr3_req(argv, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let Some(action) = rr3_req(argv, "--action") else {
        return Err(rr3_err("usage", "缺少 --action"));
    };
    let Some(ledger) = rr3_req(argv, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let line = scan::rr3_scan_append(&st, sn, action, ledger)?;
    Ok(if argv.iter().any(|a| a == "--json") {
        format!("{{\"ok\":true,\"command\":\"scan\",\"event\":{line}}}")
    } else {
        format!(
            "扫码 PASS: station={} sn={sn} action={action} ledger={ledger}",
            st.id
        )
    })
}

/// 分派入口：`station check` 与 `scan` 两条命令；其余一律用法错误。
pub fn rr3_dispatch(argv: &[String]) -> Result<String, Rr3Err> {
    match argv.first().map(String::as_str) {
        Some("station") if argv.get(1).map(String::as_str) == Some("check") => {
            rr3_station_cmd(&argv[2..])
        }
        Some("scan") => rr3_scan_cmd(&argv[1..]),
        _ => Err(rr3_err(
            "usage",
            "用法: rr3-prod station check --config <工位配置.toml> [--json] | \
             rr3-prod scan --config <工位配置.toml> --sn <SN> --action <动作> --ledger <jsonl> [--json]",
        )),
    }
}
