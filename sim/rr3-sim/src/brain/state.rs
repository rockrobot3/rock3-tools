// SPDX-License-Identifier: Apache-2.0
//! 会话与状态账：夹具、进程起停、有界等待与巡检报告。

use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::assemble::rr3_ctl_status_rows;
use crate::drill::{
    rr3_cleanup_owned, rr3_require_bins, rr3_wait_modules, Rr3SimArgs, RR3_SIM_MODULE_A,
    RR3_SIM_MODULE_B, RR3_SIM_MODULE_BRAIN,
};

use super::{
    rr3_brain_cfg_text, rr3_brain_defaults, rr3_brain_manifests, RR3_BRAIN_TURN_MARK,
    RR3_INTERACT_TTS_MARK,
};

mod setup;
use setup::*;
mod procs;
pub(crate) use procs::*;

/// 演练就绪上界环境裁决（单一读点）：未设 → 60s；已设但非 UTF-8 或非法
/// （须 ≥1000 的毫秒整数）→ 点名拒，不静默回落缺省（真板档拉长超时设错时，
/// 静默回 60s 会让演练在等真人说话处莫名超时）。
pub(crate) fn rr3_deadline_env(raw: Option<OsString>) -> Result<Duration, String> {
    const DEFAULT_S: u64 = 60;
    let Some(os) = raw else {
        return Ok(Duration::from_secs(DEFAULT_S));
    };
    let Some(s) = os.to_str() else {
        return Err(
            "环境变量 RR3_BRAIN_READY_DEADLINE_MS 已设置但非 UTF-8（拒绝回落缺省 60s）".into(),
        );
    };
    s.trim()
        .parse::<u64>()
        .ok()
        .filter(|ms| *ms >= 1000)
        .map(|ms| Duration::from_secs(ms / 1000))
        .ok_or_else(|| {
            format!(
                "环境变量 RR3_BRAIN_READY_DEADLINE_MS 非法（收到 {s:?}，须为 ≥1000 的毫秒整数）"
            )
        })
}

/// 面板地址环境裁决（单一读点）：未设 → 演练缺省回环；已设但空/空白或
/// 非 UTF-8 → 点名拒（手机/局域网面板面设错时，静默回回环会让人连不上面板）。
pub(crate) fn rr3_panel_env(raw: Option<OsString>) -> Result<String, String> {
    let Some(os) = raw else {
        return Ok(crate::drill::RR3_SIM_PANEL_ADDR.to_string());
    };
    let Some(s) = os.to_str().map(str::trim).filter(|v| !v.is_empty()) else {
        return Err(
            "环境变量 RR3_PANEL_ADDR 已设置但为空或非 UTF-8（拒绝回落演练缺省回环）".into(),
        );
    };
    Ok(s.to_string())
}

pub fn rr3_brain_drill(a: &Rr3SimArgs) -> Result<String, String> {
    let bins = rr3_brain_bins(a)?;
    let (audio_backend, sink_backend, cloud_real, brain_base_url) = rr3_brain_defaults(a);
    let fix = rr3_brain_fix(a, &bins, cloud_real, &brain_base_url)?;
    let deadline = rr3_deadline_env(std::env::var_os("RR3_BRAIN_READY_DEADLINE_MS"))?;
    let panel_addr = rr3_panel_env(std::env::var_os("RR3_PANEL_ADDR"))?;
    let ctx = Rr3BrainCtx {
        bins: &bins,
        fix: &fix,
        audio_backend: &audio_backend,
        sink_backend: &sink_backend,
        cloud_real,
        deadline,
        panel_addr: &panel_addr,
    };
    let mut children: Vec<(String, Child)> = Vec::new();
    let mut report = String::new();
    let outcome = rr3_brain_run(&ctx, &mut children, &mut report);
    rr3_brain_finish(&ctx, a, children, outcome, report)
}

/// 收尾面：--keep 保留现场或杀全部子进程；成功附录演练结论，失败附日志位置。
fn rr3_brain_finish(
    ctx: &Rr3BrainCtx,
    a: &Rr3SimArgs,
    children: Vec<(String, Child)>,
    outcome: Result<(), String>,
    report: String,
) -> Result<String, String> {
    let cloud_label = format!("云端 {}", rr3_brain_cloud_word(ctx));
    let chain_label = format!(
        "rrd + rr3-sense({}) + rr3-brain + rr3-interact({})",
        ctx.audio_backend, ctx.sink_backend
    );
    let ok_line = rr3_brain_ok_line(a.keep, &cloud_label, &chain_label);
    if a.keep {
        rr3_brain_keep(ctx);
        return rr3_brain_done(outcome, report, &ctx.fix.workdir, true, &ok_line);
    }
    rr3_teardown_procs(children, &ctx.fix.socket);
    let ok = outcome.is_ok();
    rr3_cleanup_owned(&ctx.fix.workdir, ctx.fix.owned, a.keep, ok);
    rr3_brain_done(outcome, report, &ctx.fix.workdir, false, &ok_line)
}

/// 结论文案：`--keep` 档链条在括号内（全角冒号分隔），常规档在括号后分列。
fn rr3_brain_ok_line(keep: bool, cloud_label: &str, chain_label: &str) -> String {
    if keep {
        format!("\n=== 演练结论 ===\n全语音对话闭环 OK（{cloud_label}：{chain_label}）\n")
    } else {
        format!("\n=== 演练结论 ===\n全语音对话闭环 OK（{cloud_label}）：{chain_label}\n")
    }
}

/// `--keep`：打印现场保留与手动收尾指引（不杀子进程）。
fn rr3_brain_keep(ctx: &Rr3BrainCtx) {
    println!(
        "rr3-sim --brain: --keep 保留现场：socket={} workdir={}",
        ctx.fix.socket.display(),
        ctx.fix.workdir.display()
    );
    println!(
        "rr3-sim --brain: 手动收尾：kill 上述进程；rm -rf {:?}",
        ctx.fix.workdir
    );
}

/// 收尾结论：成功追加结论文本；失败带回现场位置（`--keep` 不追加日志路径）。
fn rr3_brain_done(
    outcome: Result<(), String>,
    mut report: String,
    workdir: &Path,
    keep: bool,
    ok_line: &str,
) -> Result<String, String> {
    if let Err(e) = outcome {
        return Err(rr3_brain_fail(e, workdir, keep));
    }
    report.push_str(ok_line);
    Ok(report)
}

/// 失败面：`--keep` 原样带回；否则补现场日志位置。
fn rr3_brain_fail(e: String, workdir: &Path, keep: bool) -> String {
    if keep {
        return e;
    }
    format!("{e}\n（现场日志在 {workdir:?}）")
}

/// 演练上下文（一次演练内的不变量；只读借用，便于按阶段拆函数）。
struct Rr3BrainCtx<'a> {
    bins: &'a Rr3BrainBins,
    fix: &'a Rr3BrainFix,
    audio_backend: &'a str,
    sink_backend: &'a str,
    cloud_real: bool,
    deadline: Duration,
    panel_addr: &'a str,
}

/// 演练主体：起 rrd → 等 bind → 起外部两模块 → 有界等证据 → 状态巡检。
fn rr3_brain_run(
    ctx: &Rr3BrainCtx,
    children: &mut Vec<(String, Child)>,
    report: &mut String,
) -> Result<(), String> {
    rr3_brain_up_rrd(ctx, children)?;
    // 等 rrd bind 完套接字再起外部模块：sense 由 rrd spawn（bind 后），
    // interact/brain 是外部进程，抢跑会撞 ENOENT（模块按契约快速退，不重试）
    wait_socket_exists(&ctx.fix.socket, ctx.deadline)?;
    rr3_brain_up_ext(ctx, children)?;
    rr3_brain_wait(ctx, report)
}

/// 起 rrd（boot spawn rr3-sense，sim burst 正弦源）。
fn rr3_brain_up_rrd(ctx: &Rr3BrainCtx, children: &mut Vec<(String, Child)>) -> Result<(), String> {
    let fix = ctx.fix;
    let rrd_log = fix.workdir.join("rrd.log");
    let log = Stdio::from(
        std::fs::File::create(&rrd_log).map_err(|e| format!("建 {rrd_log:?} 失败: {e}"))?,
    );
    let rrd = rr3_brain_rrd_cmd(ctx, log)
        .spawn()
        .map_err(|e| format!("起 rrd 失败: {e}"))?;
    let rrd_pid = rrd.id();
    children.push(("rrd".into(), rrd));
    println!(
        "rr3-sim --brain: rrd 已起 pid={rrd_pid}，socket={}，音频={}（源）/ {}（回放），云={}",
        fix.socket.display(),
        ctx.audio_backend,
        ctx.sink_backend,
        rr3_brain_cloud_word(ctx),
    );
    Ok(())
}

/// rrd 命令面（boot spawn rr3-sense；burst 波形让 VAD 周期发边沿）。
fn rr3_brain_rrd_cmd(ctx: &Rr3BrainCtx, log: Stdio) -> Command {
    let fix = ctx.fix;
    let mut cmd = Command::new(&ctx.bins.rrd);
    cmd.arg("--socket")
        .arg(&fix.socket)
        .arg("--manifest")
        .arg(&fix.m_sense)
        .arg("--boot-role")
        .arg("resident")
        .args(["--pre-register-timeout-ms", "3000"])
        .env("RR3_HAL_BACKEND", ctx.audio_backend)
        // burst（1s 正弦 + 1s 静音循环）：VAD 周期性发 onset/offset，
        // brain 晚于首个 onset 注册也能赶上下一轮——sine 恒有声只发一次 onset
        .env("RR3_HAL_SIM_WAVE", "burst")
        .stdout(log)
        .stderr(Stdio::inherit());
    cmd
}

/// 云端档位的报告词（real/mock）。
fn rr3_brain_cloud_word(ctx: &Rr3BrainCtx) -> &'static str {
    if ctx.cloud_real {
        "real"
    } else {
        "mock"
    }
}

/// 外部起 interact 与 brain（两个真模块，各自日志进 workdir）。
fn rr3_brain_up_ext(ctx: &Rr3BrainCtx, children: &mut Vec<(String, Child)>) -> Result<(), String> {
    let fix = ctx.fix;
    rr3_brain_up_ic(ctx, children)?;

    let bc = rr3_brain_cmd(ctx);
    let brain_log = fix.workdir.join("brain.log");
    let brain_child = rr3_spawn_logged(bc, &brain_log, RR3_SIM_MODULE_BRAIN)?;
    children.push((RR3_SIM_MODULE_BRAIN.into(), brain_child));
    Ok(())
}

/// brain 进程的命令面（总线/清单/云档/config 全在此接线）。
fn rr3_brain_cmd(ctx: &Rr3BrainCtx) -> Command {
    let fix = ctx.fix;
    let mut bc = Command::new(&ctx.bins.brain);
    bc.env("RR3_BUS_PATH", &fix.socket)
        .env("RR3_MANIFEST", &fix.m_brain)
        .env("RR3_BRAIN_CLOUD", rr3_brain_cloud_word(ctx))
        .env("RR3_BRAIN_CONFIG", &fix.brain_cfg);
    bc
}

/// 外部起 interact（回放面独立后端；面板地址可被 env 覆盖）。
fn rr3_brain_up_ic(ctx: &Rr3BrainCtx, children: &mut Vec<(String, Child)>) -> Result<(), String> {
    let fix = ctx.fix;
    let ic = rr3_ic_cmd(ctx);
    let interact_log = fix.workdir.join("interact.log");
    let interact_child = rr3_spawn_logged(ic, &interact_log, RR3_SIM_MODULE_B)?;
    children.push((RR3_SIM_MODULE_B.into(), interact_child));
    Ok(())
}

/// interact 进程的命令面（回放面后端 + 面板地址 + config 接线）。
fn rr3_ic_cmd(ctx: &Rr3BrainCtx) -> Command {
    let fix = ctx.fix;
    let mut ic = Command::new(&ctx.bins.interact);
    ic.env("RR3_BUS_PATH", &fix.socket)
        .env("RR3_MANIFEST", &fix.m_interact)
        // 回放面独立后端（A 批 c4）：interact 吃 sink_backend——esp32 源档下
        // 源（rrd/sense）与回放（interact）分列，同一 UART 的 flock 排他
        // 天然不成立
        .env("RR3_HAL_BACKEND", ctx.sink_backend)
        // 面板地址：用户显式给的 RR3_PANEL_ADDR 优先（手机/局域网面板面），
        // 未给才落演练缺省回环 18080
        .env("RR3_PANEL_ADDR", ctx.panel_addr)
        .env("RR3_INTERACT_CONFIG", &fix.interact_cfg);
    ic
}

/// 有界等：三模块 running → brain 轮次完成 → interact 播放过 → 拒绝发布为 0。
fn rr3_brain_wait(ctx: &Rr3BrainCtx, report: &mut String) -> Result<(), String> {
    let fix = ctx.fix;
    rr3_wait_modules(
        || rr3_ctl_status_rows(&ctx.bins.rrctl, &fix.socket),
        &[
            (RR3_SIM_MODULE_A, "running"),
            (RR3_SIM_MODULE_B, "running"),
            (RR3_SIM_MODULE_BRAIN, "running"),
        ],
        ctx.deadline,
    )?;
    report.push_str("\n=== 三模块 running ===\n");
    rr3_brain_logs_wait(ctx, report)?;
    rr3_brain_status(ctx, report)
}

/// 巡检面：`rr3-ctl status` 的 denied_publish 归零门与状态表入报告。
fn rr3_brain_status(ctx: &Rr3BrainCtx, report: &mut String) -> Result<(), String> {
    let status_out = rr3_ctl_denied_zero(
        &ctx.bins.rrctl,
        &ctx.fix.socket,
        "denied_publish ≠ 0：brain 的发布被 rrd 拒了",
    )?;
    report.push_str("\n=== rr3-ctl status 巡检 ===\n");
    report.push_str(&status_out);
    Ok(())
}

/// 两处留痕：brain 轮次完成行 → interact TTS 播放行（各按演练 deadline 有界等）。
fn rr3_brain_logs_wait(ctx: &Rr3BrainCtx, report: &mut String) -> Result<(), String> {
    let brain_log = ctx.fix.workdir.join("brain.log");
    wait_log_contains(&brain_log, RR3_BRAIN_TURN_MARK, ctx.deadline)?;
    report.push_str(&format!(
        "brain 日志出现「{RR3_BRAIN_TURN_MARK}」（云端 mock 的整轮 ASR→LLM→TTS 已走通）\n"
    ));
    rr3_interact_trace(ctx, report)
}

/// interact 播放留痕（brain 的 rr3.call 播放点名已应答）。
fn rr3_interact_trace(ctx: &Rr3BrainCtx, report: &mut String) -> Result<(), String> {
    let interact_log = ctx.fix.workdir.join("interact.log");
    wait_log_contains(&interact_log, RR3_INTERACT_TTS_MARK, ctx.deadline)?;
    report.push_str(&format!(
        "interact 日志出现「{RR3_INTERACT_TTS_MARK}」（brain 的 rr3.call 播放点名已应答）\n"
    ));
    Ok(())
}
