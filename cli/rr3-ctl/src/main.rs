// SPDX-License-Identifier: Apache-2.0
//! rr3-ctl —— 总线侧运维 CLI。
//!
//! 规划能力（architecture.md §3）：查在册模块与健康状态、取日志、触发 OTA、
//! 读运维计数、系统重启、装配快照与契约审计。F3（ADR-0010）起子命令经 UDS 真连
//! rrd 的事务面（0.0.4 批B 起 CLI 与 ctl 白名单对齐；续轮十五补 wiring/contracts）：
//! 一次性控制连接，一问一答即断；`ota` 走在线升级（显式参数 + `--confirm`，rrd
//! 执行面委托 `rr3-ota-ctl online-upgrade`）；`reboot` 缺省恒拒，解锁面在装机环境
//! （rrd 执行面双重门），CLI 不加本地门。命令实现不得绕过 rrd 的鉴权语义。

mod commands;

use rr_ipc::{rr3_bus_env, RR3_BUS_PATH_ENV, RR3_UDS_PATH_DEFAULT};

fn usage() -> ! {
    eprintln!("用法: rr3-ctl [--bus-path <path>] <命令>");
    eprintln!(
        "命令: {}（status/health/logs/counters/wiring/contracts 实查 rrd；\
         ota 在线升级需显式参数与 --confirm；reboot 缺省恒拒，解锁面在装机环境）",
        commands::COMMANDS.join(" | ")
    );
    eprintln!(
        "      ota --url <基址> --platform <p> --board <b> --version <v> \
         (--pub <文件>|--pub-dir <目录>) --slot <rr_a|rr_b> \
         (--slot-dev <设备>|--dev-dir <目录>) --bootconf <路径> --env <路径> \
         --cmdline <路径> --altcmd <命令> --limit <次数> --confirm \
         [--current-version <v>] [--allow-downgrade]"
    );
    eprintln!(
        "      ota-check [--index-url <url>] [--channel <通道>] [--mode check] \
         （只读检查更新：返回 action/current/latest/reason）"
    );
    eprintln!(
        "      tail <topic> [--count N] [--secs S]（注册为观察者订阅事件，\
         N 条或超时退出；JSONL 走 stdout）"
    );
    eprintln!("      logs --unit <name>（直读 <socket>.log/<name>.log 最近 50 行；不发总线）");
    eprintln!("      logs --file（直读 <socket>.log/rrd.log 最近 50 行；跨重启与超环容量仍可读）");
    eprintln!(
        "      logs --audit（直读 <socket>.log/audit.jsonl 最近 200 条；写操作与授权拒绝审计尾）"
    );
    eprintln!("      diag --out <目录>（导出脱敏诊断包：状态/健康/计数/契约/装配/日志+单元日志+manifest）");
    eprintln!("      flow list | get --op <id> | start|advance --params <json文件>（流程账本查询与建/推进；params 为 JSON 对象文件）");
    eprintln!("      panel token --path|--show|--rotate [--file <path>]（面板令牌文件运维）");
    eprintln!("      ble pin --path|--show|--rotate [--file <path>]（BLE 配对码受控展示/轮换）\n      connect --show [--file <path>]（配网热点接入卡片受控展示）");
    std::process::exit(2)
}

/// 命令行解析结果：总线覆盖路径、命令名、命令后的余参。
struct Rr3Args {
    bus: Option<String>,
    cmd: Option<String>,
    rest: Vec<String>,
}

/// 解析成 (`--bus-path` 值, 命令名, 余参)。`--bus-path` 缺值即用法错误。
fn parse(args: &[String]) -> Rr3Args {
    let mut out = Rr3Args {
        bus: None,
        cmd: None,
        rest: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        rr3_parse_step(args, &mut i, &mut out);
        i += 1;
    }
    out
}

/// 单参数落位：`--bus-path` 消费下一槽；首个裸参是命令名，其后全部进 `rest`。
fn rr3_parse_step(args: &[String], i: &mut usize, out: &mut Rr3Args) {
    if args[*i] == "--bus-path" {
        if out.bus.is_some() {
            eprintln!("rr3-ctl: --bus-path 重复（不得覆盖前值）");
            usage();
        }
        *i += 1;
        let next = args
            .get(*i)
            .filter(|v| !v.starts_with('-') & !v.trim().is_empty());
        out.bus = Some(rr3_bus_value(next));
    } else if out.cmd.is_none() {
        out.cmd = Some(args[*i].clone());
    } else {
        out.rest.push(args[*i].clone());
    }
}

/// `--bus-path` 的值（缺值即用法错误退出）。
fn rr3_bus_value(v: Option<&String>) -> String {
    match v {
        Some(v) => v.clone(),
        None => usage(),
    }
}

/// 套接字路径优先级：命令行 > `RR3_BUS_PATH` > 契约默认值
fn resolve_bus_path(override_path: Option<&str>) -> Result<String, String> {
    if let Some(p) = override_path {
        return Ok(p.to_string());
    }
    Ok(rr3_bus_env(std::env::var_os(RR3_BUS_PATH_ENV))?.unwrap_or_else(rr3_bus_default))
}

/// 契约默认总线路径。
fn rr3_bus_default() -> String {
    RR3_UDS_PATH_DEFAULT.to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parsed = parse(&args);
    let Some(cmd) = parsed.cmd.as_deref() else {
        usage()
    };
    let bus = resolve_bus_path(parsed.bus.as_deref()).unwrap_or_else(|e| {
        eprintln!("rr3-ctl {cmd}: {e}");
        std::process::exit(1);
    });
    rr3_dispatch(cmd, &bus, &parsed.rest).map_or_else(
        |e| {
            eprintln!("rr3-ctl {cmd}: {e}");
            std::process::exit(1);
        },
        |report| {
            // tail 的事件行是流式直写 stdout 的，收尾报告为空时不留空行
            if !report.is_empty() {
                println!("{report}");
            }
        },
    );
}

/// 命令分派：`tail` 是注册型观察者（持续收帧）；`logs --unit` 直读 per-unit
/// 日志文件（不走总线）；其余十个走一次性 ctl 连接，不接受余参（多传即错，
/// 避免脚本里的参数被静默吞掉）。
fn rr3_dispatch(cmd: &str, bus: &str, rest: &[String]) -> Result<String, String> {
    if let Some(done) = rr3_cred_cmd(cmd, rest) {
        return done;
    }
    if let Some(done) = rr3_tool_cmd(cmd, bus, rest) {
        return done;
    }
    if let Some(done) = rr3_local_cmd(cmd, bus, rest) {
        return done;
    }
    if !rest.is_empty() {
        return Err(format!("{cmd} 不接受参数：{}", rest.join(" ")));
    }
    commands::run(cmd, bus)
}

/// 自带余参解析的工具子命令（`diag`/`flow`/`ota`/`ota-check`）：返回 None = 不归本支路。
fn rr3_tool_cmd(cmd: &str, bus: &str, rest: &[String]) -> Option<Result<String, String>> {
    match cmd {
        "diag" => Some(commands::diag::rr3_diag_run(bus, rest)),
        "flow" => Some(commands::rr3_flow_run(bus, rest)),
        "ota" => Some(commands::rr3_ota_run(bus, rest)),
        "ota-check" => Some(commands::rr3_ota_check_run(bus, rest)),
        _ => None,
    }
}

/// 凭据文件运维子命令（`panel` 令牌 / `ble` 配对码）：不触总线，余参自有解析。
fn rr3_cred_cmd(cmd: &str, rest: &[String]) -> Option<Result<String, String>> {
    match cmd {
        "panel" => Some(commands::rr3_panel_run(rest)),
        "ble" => Some(commands::rr3_ble_run(rest)),
        "connect" => Some(commands::rr3_conn_run(rest)),
        _ => None,
    }
}

/// 文件直读的两个子命令（批1167 自 [`rr3_dispatch`] 拆出）：`tail` 是注册型观察者，
/// `logs --unit/--file` 直读落盘文件——两者都不发总线，与其余八命令的"一问一答"是
/// 两类机制。返回 `None` = 不归本支路。
fn rr3_local_cmd(cmd: &str, bus: &str, rest: &[String]) -> Option<Result<String, String>> {
    if cmd == "tail" {
        return Some(commands::tail::rr3_tail_run(bus, rest));
    }
    if (cmd == "logs") & !rest.is_empty() {
        return Some(commands::rr3_unit_log_tail(bus, rest));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_bus_override() {
        let a = parse(&v(&["status"]));
        assert_eq!((a.bus.as_deref(), a.cmd.as_deref()), (None, Some("status")));
        assert!(a.rest.is_empty());

        let b = parse(&v(&["--bus-path", "/tmp/a.sock", "health"]));
        assert_eq!(
            (b.bus.as_deref(), b.cmd.as_deref()),
            (Some("/tmp/a.sock"), Some("health"))
        );
        // 开关在命令之后同样生效
        let c = parse(&v(&["health", "--bus-path", "/tmp/b.sock"]));
        assert_eq!(
            (c.bus.as_deref(), c.cmd.as_deref()),
            (Some("/tmp/b.sock"), Some("health"))
        );
        let d = parse(&v(&[]));
        assert_eq!((d.bus.as_deref(), d.cmd.as_deref()), (None, None));
    }

    #[test]
    fn parse_args_order() {
        let a = parse(&v(&["tail", "rr3-sense/audio/vad_start", "--count", "3"]));
        assert_eq!(a.cmd.as_deref(), Some("tail"));
        assert_eq!(a.rest, v(&["rr3-sense/audio/vad_start", "--count", "3"]));
        // 全局开关不落进余参
        let b = parse(&v(&["tail", "--secs", "5", "--bus-path", "/tmp/x", "t"]));
        assert_eq!(b.bus.as_deref(), Some("/tmp/x"));
        assert_eq!(b.rest, v(&["--secs", "5", "t"]));
    }

    #[test]
    fn bus_beats_def() {
        assert_eq!(
            resolve_bus_path(Some("/tmp/x.sock")).unwrap(),
            "/tmp/x.sock"
        );
        assert_eq!(rr3_bus_env(None).unwrap(), None);
        let ok = rr3_bus_env(Some(std::ffi::OsString::from(" /tmp/bus "))).unwrap();
        assert_eq!(ok.as_deref(), Some("/tmp/bus"));
        let e = rr3_bus_env(Some(std::ffi::OsString::from("   "))).unwrap_err();
        assert!(
            e.contains(RR3_BUS_PATH_ENV) && e.contains("拒绝回落"),
            "{e}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bad = std::ffi::OsString::from_vec(vec![0xff]);
            assert!(rr3_bus_env(Some(bad)).is_err());
        }
    }
}
