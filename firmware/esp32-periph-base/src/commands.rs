// SPDX-License-Identifier: Apache-2.0
//! 控制串口（UART0）命令行面：逐行解析与应答。
//!
//! 承载 `frame_round`（一行一答的帧级往返）、自由度参数解析与板侧运维命令
//! （状态/复位/绑定/表情等）；命令词与应答形状是板侧对外契约，改文案即改
//! 运维面。总线归属门不在本文件——写口与裁决归 `frame.rs`/`state.rs`。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::board::{FRAME_DRAIN_MAX, RR3_FACE_EXPRS, RR3_MAGIC_FIRST, UART2_BAUD_HZ};
use crate::frame::{frame_dispatch, frame_recv, frame_send_response};
use crate::link::{drain_uart_quiet, read_line, reply, UartIo};
use crate::log::{rr3_info, rr3_warn};
use crate::oled::glyph;
use crate::periph::CtlUart;
use crate::ports_impl::Rr3BoardClock;
use crate::state::{drain_audio, drain_outbox, lock_bus, now_ms, push_job, Bus, CtlState, Job};

mod info;
mod motion;

use info::{cmd_info, cmd_log};
use motion::*;

// ---------------------------------------------------------------------------
// 指令循环（批B 行面 + 批C 帧面双面并存：行面保留调试与舵机五点 SCAN 判据）
// ---------------------------------------------------------------------------

/// 帧面一轮（控制面双面分流的 0x31 分支）：收帧 + 协议门（失败丢弃不回）→ 分发
/// （校验/改状态/推作业）→ Response 回帧。UartIo 只在收/发两段活着；执行段无硬件
/// 借用（作业已推给运行面），控制面保持轻。
fn frame_round(io: &mut CtlUart, bus: &Arc<Mutex<Bus>>, ctl: &mut CtlState, first: u8) {
    let recv = {
        let mut uio = UartIo {
            uart: &mut io.uart,
            pre: Some(first),
        };
        frame_recv(&mut uio)
    };
    let req = match recv {
        Ok(r) => {
            ctl.frame_drop.reset(); // 成功一帧即复位"连续失败"
            r
        }
        Err(e) => {
            // 对端持续发坏帧时按输入速率直打（100 帧/s = 10 万行/时）：
            // 首 3 次逐条、其后每 30 次一条摘要（批684，与 pi 同纪律）。
            if ctl.frame_drop.hit() {
                rr3_warn(
                    "periph",
                    &format!("帧面丢弃（连续第 {} 次）: {e}", ctl.frame_drop.seen()),
                );
            }
            // **残尾吞净**（稳健性修复）：失败时已消费多少字节不可知（TornHeader/
            // Header 都不给出剩余量），不吞净就会让残尾被下一轮当行命令解析——
            // 垃圾指令执行 / 刷一串无人请求的 ERR。读到线静默一拍为止，上限
            // FRAME_DRAIN_MAX 防呆（见 drain_uart_quiet 注）。
            drain_uart_quiet(&mut io.uart, FRAME_DRAIN_MAX);
            return;
        }
    };
    rr3_info(
        "periph",
        &format!("帧面 id={} topic=\"{}\"", req.id, req.topic),
    );
    let result = frame_dispatch(bus, ctl, &req);
    if let Err(e) = &result {
        rr3_warn("periph", &format!("帧面业务失败 id={}: {e}", req.id));
    }
    let mut uio = UartIo {
        uart: &mut io.uart,
        pre: None,
    };
    frame_send_response(&mut uio, &req, result, &Rr3BoardClock);
}

/// 控制面主循环（**独占 UART2，不碰 I2C/LEDC**）：逐字节窥视首字节——0x31（帧
/// magic LE 首字节）走帧面 round，其余作行首字节继续收行走批B 行面。行面的硬件
/// 动作一律折成作业推给运行面；本循环只做解析/校验/改状态/回包，故慢外设不阻塞
/// 命令吞吐。未知指令 ERR（fail-closed，不猜不拖）。
pub(crate) fn cmd_loop(mut io: CtlUart, bus: Arc<Mutex<Bus>>) {
    let mut ctl = CtlState {
        prev_expr: String::from("none"),
        #[cfg(feature = "cloud")]
        ota: None,
        frame_drop: Default::default(),
        line_fail: Default::default(),
        uart_fail: Default::default(),
    };
    let _ = reply(
        &mut io.uart,
        &format!(
            "READY periph-base v0.4.0 ctrl/runtime split + serial-servo + baud{UART2_BAUD_HZ} (type HELP for commands)"
        ),
    );
    loop {
        // 先清 outbox（运行面异步回包：SCAN 逐点等）+ audio_q（批D③ 音频分片整帧
        // 上行，同线程串行写与行面字节互不交错），再窥视下一字节
        drain_outbox(&mut io.uart, &bus);
        drain_audio(&mut io.uart, &bus);
        // 窥视带 1-tick（10ms）超时：空口返回 Ok(0) 即回到轮首（转手清 outbox +
        // 让出 CPU，自主行为在运行面跑，不再占用控制面）；有字节（Ok(n≥1)）照旧
        // 双面分流（帧/行路径的后续读带 LINE_BYTE_TICKS 字节间超时，半行也不会
        // 让控制面永久挂住）。Err 才是真读失败。
        match peek_byte(&mut io) {
            Ok(None) => continue,
            Ok(Some(first)) => serve(&mut io, &bus, &mut ctl, first),
            Err(()) => rr3_uart_fail_wait(&mut ctl),
        }
    }
}

/// UART 读失败的一拍（批684 自 `cmd_loop` 拆出，降 CC）：限流打点 + 100ms 退避。
/// 100ms 固定重试是硬件恢复面，限流只压日志（首 3 次逐条、其后每 30 次摘要）。
fn rr3_uart_fail_wait(ctl: &mut CtlState) {
    if ctl.uart_fail.hit() {
        rr3_warn(
            "periph",
            &format!(
                "UART 读失败（连续第 {} 次），100ms 后重试",
                ctl.uart_fail.seen()
            ),
        );
    }
    thread::sleep(Duration::from_millis(100));
}

/// 窥视一个首字节：`Ok(None)` = 空口（已等过一个 tick），`Err` = 真读失败。
fn peek_byte(io: &mut CtlUart) -> Result<Option<u8>, ()> {
    let mut first = [0u8; 1];
    match io.uart.read(&mut first, 1) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(first[0])),
        Err(_) => Err(()),
    }
}

fn rr3_reply(io: &mut CtlUart, bus: &Arc<Mutex<Bus>>, result: Result<String, String>) {
    let dropped = match result {
        Ok(line) => !reply(&mut io.uart, &line),
        Err(e) => !reply(&mut io.uart, &format!("ERR {e}")),
    };
    if dropped {
        let mut b = lock_bus(bus);
        b.st.reply_drop = b.st.reply_drop.saturating_add(1);
    }
}

/// 一轮命令服务：首字节定面（0x31 帧面 / 其余行面），行面解析 → 分派 → 应答。
fn serve(io: &mut CtlUart, bus: &Arc<Mutex<Bus>>, ctl: &mut CtlState, first: u8) {
    if first == RR3_MAGIC_FIRST {
        frame_round(io, bus, ctl, first);
        return;
    }
    let line = match read_line(&mut io.uart, first) {
        Ok(l) => {
            ctl.line_fail.reset(); // 成功一行即复位"连续失败"
            l
        }
        Err(why) => {
            rr3_line_fail(io, ctl, why);
            return;
        }
    };
    let line = line.trim();
    if line.is_empty() {
        heartbeat(bus);
        return;
    }
    let mut parts = line.split_whitespace();
    let head = parts.next().unwrap_or("");
    let result = rr3_cmd_exec(head, &mut parts, line, bus, ctl); // 应答回写并计丢应答（TX 环满/写错时 `reply` 回 false）：宿主等的是这一
                                                                 // 行，丢了必须留痕（`INFO reply_drop`），不再静默。
    rr3_reply(io, bus, result);
}

/// 收行失败的一拍（批684 自 `serve` 拆出，降 CC）：限流打点 + ERR 回包。
/// 必须回 ERR：旧版只 eprintln 就 continue，宿主侧只看到"发了命令、永远等不到
/// 应答"（静默超时），而线上已经产的残字节还可能被下一轮当新命令解析。
/// fail-closed 且 fail-visible；打点按连续次数限流（与 pi 同纪律）。
fn rr3_line_fail(io: &mut CtlUart, ctl: &mut CtlState, why: &str) {
    if ctl.line_fail.hit() {
        rr3_warn(
            "periph",
            &format!("收行失败（连续第 {} 次）: {why}", ctl.line_fail.seen()),
        );
    }
    let _ = reply(&mut io.uart, &format!("ERR {why}"));
}

/// 空行 = 宿主音频心跳（A9.3）：不是协议命令，新旧固件都不应答；仅音频会话中计入
/// 存活时刻（旧宿主不发空行 → 永不武装看门狗）。
fn heartbeat(bus: &Arc<Mutex<Bus>>) {
    let mut b = lock_bus(bus);
    if b.st.audio_on {
        b.st.audio_host_ms = now_ms();
    }
}

/// 行面指令分派（cmd_loop 的纯解析/记账半边）：输入已切好的 head/parts 与原始行
/// （OLED 取原文保留内嵌空格），输出应答行或 ERR 文案。硬件动作一律推作业，
/// 本函数不碰慢外设；`ctl` 只承载 FACE 的前一表情记账。
fn rr3_cmd_exec(
    head: &str,
    parts: &mut std::str::SplitWhitespace<'_>,
    line: &str,
    bus: &Arc<Mutex<Bus>>,
    ctl: &mut CtlState,
) -> Result<String, String> {
    if let Some(r) = rr3_cmd_motion(head, parts, bus) {
        return r;
    }
    if let Some(r) = rr3_cmd_face(head, parts, bus, ctl) {
        return r;
    }
    if let Some(r) = rr3_cmd_ui(head, parts, line, bus) {
        return r;
    }
    #[cfg(feature = "voice-local")]
    if let Some(r) = rr3_cmd_text(head, line, bus) {
        return r;
    }
    #[cfg(feature = "cloud")]
    if head == "OTA" {
        return crate::ota::rr3_ota_exec(line, ctl);
    }
    Err(format!("unknown cmd \"{head}\"（HELP 看指令表）"))
}

fn rr3_cmd_face(
    head: &str,
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
    ctl: &mut CtlState,
) -> Option<Result<String, String>> {
    if head != "FACE" {
        return None;
    }
    let r = match parts.next() {
        Some(expr) if RR3_FACE_EXPRS.contains(&expr) => {
            ctl.prev_expr = expr.to_string();
            lock_bus(bus).st.oled_hold = false;
            crate::state::rr3_expr_set(bus, expr);
            Ok(format!("OK face={expr}"))
        }
        Some(other) => Err(format!(
            "expression 不在白名单: \"{other}\"（可选: {}）",
            RR3_FACE_EXPRS.join("/")
        )),
        None => Err(format!(
            "FACE 需表情参数（可选: {}）",
            RR3_FACE_EXPRS.join("/")
        )),
    };
    Some(r)
}

type Rr3UiFn = fn(&Arc<Mutex<Bus>>) -> Result<String, String>;

const RR3_UI_CMDS: [(&str, Rr3UiFn); 5] = [
    ("HELP", cmd_help),
    ("RAIL", cmd_rail),
    ("INFO", cmd_info),
    ("FONT", cmd_font),
    ("LOG", cmd_log),
];

fn rr3_ui_bus(head: &str, bus: &Arc<Mutex<Bus>>) -> Option<Result<String, String>> {
    let (_, f) = RR3_UI_CMDS.iter().find(|(k, _)| *k == head)?;
    Some(f(bus))
}

fn rr3_cmd_ui(
    head: &str,
    parts: &mut std::str::SplitWhitespace<'_>,
    line: &str,
    bus: &Arc<Mutex<Bus>>,
) -> Option<Result<String, String>> {
    if let Some(r) = rr3_ui_bus(head, bus) {
        return Some(r);
    }
    let r = match head {
        "OLED" => cmd_oled(head, line, bus),
        "AUDIO" => cmd_audio(parts, bus),
        _ => return None,
    };
    Some(r)
}

/// `TEXT <文本>`：桥/串口文本走本地唤醒门与意图（voice-local 离线应答/舵机）。
#[cfg(feature = "voice-local")]
fn rr3_cmd_text(head: &str, line: &str, bus: &Arc<Mutex<Bus>>) -> Option<Result<String, String>> {
    if head != "TEXT" {
        return None;
    }
    let text = line[head.len()..].trim();
    if text.is_empty() {
        return Some(Err("TEXT 缺文本参数".into()));
    }
    crate::dialog::rr3_local_text(bus, text);
    Some(Ok("OK text local".into()))
}

fn cmd_help(_bus: &Arc<Mutex<Bus>>) -> Result<String, String> {
    let (pl, ph) = crate::board::ui_range(crate::servo::Axis::Pan);
    let (tl, th) = crate::board::ui_range(crate::servo::Axis::Tilt);
    let pc_ui = crate::board::ui_center(crate::servo::Axis::Pan);
    let tc_ui = crate::board::ui_center(crate::servo::Axis::Tilt);
    let (p0, p1, pc) = crate::servo::RR3_AXIS_PAN;
    let (t0, t1, tc) = crate::servo::RR3_AXIS_TILT;
    let mut help = format!("CMDS: OLED <text>（全屏 4 行中英文，≤64 字） | FACE <idle|blink|talk|think|happy|listen|turn|sleepy|surprised|angry|sad|confused|focus|love|dizzy|scared> | PAN <deg> | TILT <deg> | SERVO <pan> <tilt> | SCAN | WANDER [STOP] | RAIL | AUDIO ON|OFF | INFO | LOG | HELP  (面板/命令逻辑角：pan {pl}~{ph} 中位 {pc_ui}；tilt {tl}~{th}，中位 {tc_ui}=屏幕垂直、负值抬头、正值低头；物理 raw 档 pan [{p0},{p1}]/{pc}、tilt [{t0},{t1}]/{tc}；SERVO/SCAN 串行先左右后俯仰；RAIL 采一次 5V 轨压；");
    help.push_str(&format!("AUDIO ON 起双麦 16k 双声道分片上行@{UART2_BAUD_HZ}，宿主 rr3-audio-rec 收流落 wav；开机默认表情 idle + 姿态 P090 T000)"));
    #[cfg(feature = "cloud")]
    let help = format!("{help} | OTA BEGIN <len> <crc32> | OTA DATA <seq> <hex> | OTA END | OTA ABORT | OTA STATUS | OTA REBOOT（S3 full 经 UART2 桥推送升级，宿主 rr3-flash ota-push）");
    Ok(help)
}

/// `OLED <text>`：参数取原始行去指令头，保留内嵌空格（全屏 4 行 16px 中英文混排，
/// ≤64 字符 / ≤192 UTF-8 字节，`\n` 由换行注入）。控制面记账 + 排队，运行面出字。
fn cmd_oled(head: &str, line: &str, bus: &Arc<Mutex<Bus>>) -> Result<String, String> {
    let rest = line[head.len()..].trim_start();
    if rest.is_empty() {
        return Err("OLED 缺文本参数".into());
    }
    let bad = rest.chars().any(|c| c.is_control());
    if bad || rest.len() > 192 || rest.chars().count() > 64 {
        return Err("OLED 文本须 ≤64 字符/192B 且不含控制字符（支持中文全屏 4 行）".into());
    }
    {
        let mut b = lock_bus(bus);
        b.st.last_text = rest.to_string();
        b.st.status_mode = false;
        b.st.frame_mode = false;
        b.st.expr_mode = false;
    }
    push_job(bus, Job::RedrawOled);
    Ok(format!("OK oled \"{rest}\""))
}

fn cmd_rail(bus: &Arc<Mutex<Bus>>) -> Result<String, String> {
    push_job(bus, Job::SampleRail);
    Ok("OK rail sample queued".into())
}

/// 音频上行开关（批D③）：ON 后 mic 线攒满分片（2048 帧 = 128ms）即组 Event 帧推
/// audio_q，控制面每轮 drain_audio 整帧写 UART2。OFF 后队列余片仍照常发完
/// （drain_audio 不看开关），mic 线不再攒新片。宿主心跳走**空行**（A9.3，见
/// cmd_loop 空行分支）：ON/OFF 归零心跳时刻，看门狗只认本会话内的空行——旧宿主
/// 不发空行时永不启用。
fn cmd_audio(
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Result<String, String> {
    let on = match parts.next() {
        Some("ON") => true,
        Some("OFF") => false,
        _ => return Err("AUDIO 需 ON|OFF 参数".into()),
    };
    {
        let mut b = lock_bus(bus);
        b.st.audio_on = on;
        b.st.audio_host_ms = 0;
    }
    Ok(if on { "OK audio on" } else { "OK audio off" }.into())
}

/// `FONT` 字模自检护栏：打印 "ABC123" 的 5x7 字模 hex，供人工比对。
fn cmd_font(_bus: &Arc<Mutex<Bus>>) -> Result<String, String> {
    let hex: Vec<String> = "ABC123"
        .bytes()
        .map(|c| {
            glyph(c)
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>()
        })
        .collect();
    Ok(format!("FONT ABC123 = {}", hex.join(",")))
}
