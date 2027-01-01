// SPDX-License-Identifier: Apache-2.0
//! 主机 verify-boot 健康门（U25）：rrd active + 面板 healthz + 六模块 running +
//! 聚合零降级，远端 5 次/1s 稳定窗逐拍复检；输出文本由纯函数判据评分。

pub(super) const RR3_HOST_POS: [&str; 2] = ["RR3_HEALTH rrd=active", "RR3_HEALTH panel=ok"];

const RR3_HOST_NAMES: [&str; 6] = [
    "rr3-act",
    "rr3-brain",
    "rr3-connect",
    "rr3-interact",
    "rr3-power",
    "rr3-sense",
];

/// 远端探针：5 拍稳定窗（每拍 1s）全绿才放行；尾拍回显结构化证据供判据评分。
pub(super) fn rr3_host_probe() -> &'static str {
    "i=0; while [ \"$i\" -lt 5 ]; do \
     if command -v systemctl >/dev/null 2>&1; then systemctl is-active --quiet rrd || exit 1; \
     else pidof rrd >/dev/null || exit 1; fi; \
     curl -fsS --max-time 3 \"http://${RR3_PANEL_ADDR:-127.0.0.1:8080}/api/healthz\" >/dev/null || exit 1; \
     rr3-ctl status >/dev/null || exit 1; rr3-ctl health >/dev/null || exit 1; \
     i=$((i+1)); [ \"$i\" -lt 5 ] && sleep 1; done; \
     echo \"RR3_HEALTH rrd=active\"; echo \"RR3_HEALTH panel=ok\"; echo \"RR3_HEALTH stable=5\"; \
     curl -fsS --max-time 3 \"http://${RR3_PANEL_ADDR:-127.0.0.1:8080}/api/healthz\"; echo; \
     rr3-ctl status; rr3-ctl health"
}

pub(super) fn rr3_probe_for(is_host: bool, pos: &mut Vec<String>) -> &'static str {
    if is_host {
        *pos = RR3_HOST_POS.iter().map(|s| s.to_string()).collect();
        return rr3_host_probe();
    }
    super::ssh::rr3_ssh_probe()
}

fn rr3_row(line: &str) -> Option<(String, String)> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    let ok = toks.len() >= 3 && toks[0].starts_with("rr3-");
    ok.then(|| (toks[0].to_string(), toks[2].to_string()))
}

/// 解析 `rr3-ctl status/health` 输出中的模块行：每张 NAME 表一组 (name, phase)。
fn rr3_host_tables(text: &str) -> Vec<Vec<(String, String)>> {
    let mut tables: Vec<Vec<(String, String)>> = Vec::new();
    let mut cur: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with("NAME") {
            tables.push(std::mem::take(&mut cur));
            continue;
        }
        if let Some(row) = rr3_row(line) {
            cur.push(row);
        }
    }
    tables.push(cur);
    tables.retain(|t| !t.is_empty());
    tables
}

fn rr3_phase<'a>(rows: &'a [(String, String)], name: &str) -> &'a str {
    rows.iter()
        .find(|(x, _)| x == name)
        .map_or("缺席", |(_, p)| p.as_str())
}

fn rr3_bad_mods(rows: &[(String, String)]) -> String {
    let bad: Vec<String> = RR3_HOST_NAMES
        .iter()
        .filter_map(|n| {
            let ph = rr3_phase(rows, n);
            (ph != "running").then(|| format!("{n}={ph}"))
        })
        .collect();
    if bad.is_empty() {
        "ok".to_string()
    } else {
        bad.join(",")
    }
}

fn rr3_table_errs(tables: &[Vec<(String, String)>]) -> Vec<String> {
    let mut errs = Vec::new();
    for (idx, what) in ["ctl.status", "ctl.health"].iter().enumerate() {
        let rows = tables.get(idx).map(Vec::as_slice).unwrap_or(&[]);
        let bad = rr3_bad_mods(rows);
        if bad != "ok" {
            errs.push(format!("{what} 六模块未全 running（{bad}）"));
        }
    }
    errs
}

/// 健康门判据（纯函数）：面板健康应答 + 稳定窗标记 + 双表六模块 + 聚合零降级。
pub(super) fn rr3_host_check(text: &str, errs: &mut Vec<String>) {
    let tables = rr3_host_tables(text);
    let has = |pat: &str| text.contains(pat);
    let panel_ok = ["\"module\":\"rr3-interact\"", "\"ok\":true"]
        .iter()
        .all(|p| has(p));
    let stable_ok = has("RR3_HEALTH stable=5");
    let agg_ok = ["restart_exhausted=0", "watchdog_overruns=0"]
        .iter()
        .all(|p| has(p));
    let checks = [
        (
            !panel_ok,
            "面板 /api/healthz 未 ok 或缺 module=rr3-interact",
        ),
        (!stable_ok, "健康稳定窗（5×1s）未完成"),
        (
            !agg_ok,
            "ctl.health 聚合异常（restart_exhausted/watchdog_overruns 非 0）",
        ),
    ];
    let issues: Vec<String> = checks
        .into_iter()
        .filter_map(|(bad, msg)| bad.then_some(msg.to_string()))
        .collect();
    errs.extend(issues);
    errs.extend(rr3_table_errs(&tables));
}
