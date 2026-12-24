// SPDX-License-Identifier: Apache-2.0
//! 子命令实现（F3 / ADR-0010；CLI 与 ctl 白名单对齐）：九个 `rr3.ctl.*` 查询经 UDS 送达
//! rrd 的事务面（含 `wiring` / `contracts` 两个只读面）。
//!
//! 每个子命令是一次一次性控制连接（ADR-0010 裁定 2）：连接 → 发一帧 `Request`（dst=rrd、
//! 方法 `rr3.ctl.*`、src_task 按契约填 0）→ 收一帧 `Response` → 渲染成人读文本退出。
//! rrd 侧不注册、不记账，一问一答即断。
//!
//! JSON 形状是 rrd ↔ rr3-ctl 的内部协议契约，不作为 CLI 的输出格式承诺（ADR-0010 裁定
//! 6）：`format_*` 系列把应答渲染成对齐的文本表，是人读的——渲染面在 `render.rs`，
//! 装配/契约两个快照读面在 `surface.rs`。
//!
//! `reboot` 是八方法里唯一的写侧：CLI 不加本地门——rrd 执行面的双重门（cfg(linux) 且 env
//! `RR3_REBOOT_OK=1`）是唯一真值点，CLI 加门即第二真值；被拒时回显 rrd 文案并以非 0 退出。
//! `tail` 是唯一的注册型子命令：rrd 只向在册连接广播 Event，一次性控制连接收不到业务帧，
//! 故它走模块侧客户端（见 [`tail`]），与本文件的一次性查询分属两种连接语义。

pub mod diag;
pub mod panel;
pub mod tail;
mod unit_log;
pub use panel::rr3_panel_run;
pub use unit_log::rr3_unit_log_tail;

use serde_json::{json, Value};

/// 命令面与 rrd 的 ctl 白名单逐一同名对齐（`rr3.ctl.<cmd>`）；`domain.set` 是
/// 写口，按安全链评审单列，不在本 CLI 面
pub const COMMANDS: [&str; 9] = [
    "status",
    "health",
    "logs",
    "ota",
    "counters",
    "reboot",
    "wiring",
    "contracts",
    "cfg",
];

/// 一次查询的读超时：rrd 不回就报错退出，不挂死运维的 shell
const RR3_CTL_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// 客户端帧的 src_task 按契约填 0：未注册连接没有 rrd 分配的 task，与注册帧同口径
const RR3_CTL_SRC_TASK: u64 = 0;

/// 错误信封渲染（单点）：rrd 的拒应答统一成 `cmd 被拒（code N）：msg`。缺字段
/// 以 `?` 占位而不是丢信息——"被拒"这一事实比拒因字段的完整度更重要。
fn rr3_ctl_reject(cmd: &str, envelope: &Value) -> Option<String> {
    let err = envelope.get("error")?;
    Some(format!(
        "{cmd} 被拒（code {}）：{}",
        rr3_reject_code(err),
        rr3_reject_msg(err)
    ))
}

/// 拒因码（缺字段以 `?` 占位）。
fn rr3_reject_code(err: &Value) -> String {
    err.get("code")
        .map(Value::to_string)
        .unwrap_or_else(|| "?".into())
}

/// 拒因文案（缺字段以 `?` 占位）。
fn rr3_reject_msg(err: &Value) -> &str {
    err.get("message").and_then(Value::as_str).unwrap_or("?")
}

pub fn run(cmd: &str, bus: &str) -> Result<String, String> {
    run_with_params(cmd, bus, json!({}))
}

/// 带 params 的一次 ctl 往返（`ota` 在线升级参数走此口；其余命令空对象）。
pub fn run_with_params(cmd: &str, bus: &str, params: Value) -> Result<String, String> {
    rr3_cmd_known(cmd)?;
    let envelope = rr3_ctl_query(bus, &format!("rr3.ctl.{cmd}"), &params)?;
    rr3_ctl_answer(cmd, &envelope)
}

/// 信封先行判拒、成功再分派渲染（判据次序：先 ensure 后 render）。
fn rr3_ctl_answer(cmd: &str, envelope: &Value) -> Result<String, String> {
    rr3_ctl_ensure(cmd, envelope)?;
    rr3_ctl_render(cmd, envelope)
}

/// 读文本前打开普通文件（单 fd 形制门）：unix 侧 `O_NOFOLLOW|O_NONBLOCK` 单次
/// open（符号链接 open 即 ELOOP、FIFO 不阻塞），随后用同一句柄 `fstat` 判普通
/// 文件——形制校验与读取共用一个 fd，无「先 symlink_metadata 再按路径 open」的
/// TOCTOU 窗（条目1109 同族）。打开失败带路径（缺文件时现场一眼看出找的是哪个
/// 路径）。
pub(super) fn rr3_open_regular(path: &std::path::Path) -> Result<std::fs::File, String> {
    #[cfg(unix)]
    let opened = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
    };
    #[cfg(not(unix))]
    let opened = std::fs::symlink_metadata(path).and_then(|md| {
        md.is_file()
            .then_some(())
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "不是普通文件或为符号链接（拒绝打开，防读穿/FIFO/设备阻塞）",
                )
            })
            .and_then(|()| std::fs::File::open(path))
    });
    let f = opened.map_err(|e| {
        format!(
            "读 {} 失败: {e}（不是普通文件或为符号链接均拒，防读穿/FIFO/设备阻塞）",
            path.display()
        )
    })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!(
            "{} 不是普通文件或为符号链接（拒绝打开，防读穿/FIFO/设备阻塞）",
            path.display()
        ));
    }
    Ok(f)
}

/// 命令必须在白名单（未知命令点名可用项）。
fn rr3_cmd_known(cmd: &str) -> Result<(), String> {
    if !COMMANDS.contains(&cmd) {
        return Err(format!("未知命令 {cmd}，可用：{}", COMMANDS.join(" | ")));
    }
    Ok(())
}

/// 错误信封统一走 Err：ota 的参数/确认门拒（rrd 回 Invalid/Permission）与
/// reboot 的缺省恒拒（文案点双重门）都落在这一条上。
fn rr3_ctl_ensure(cmd: &str, envelope: &Value) -> Result<(), String> {
    rr3_ctl_reject(cmd, envelope).map_or(Ok(()), Err)
}

/// 渲染器签名（信封 → 人读文本）。
type Renderer = fn(&Value) -> Result<String, String>;

/// 命令 → 渲染器（表驱动，与 COMMANDS 白名单同名）。
const RENDERERS: [(&str, Renderer); 9] = [
    ("status", format_status),
    ("health", format_health),
    ("logs", format_logs),
    ("ota", format_ota),
    ("counters", format_counters),
    ("reboot", format_reboot),
    ("wiring", format_wiring),
    ("contracts", format_contracts),
    ("cfg", format_cfg),
];

/// 成功信封按命令分派到各自的渲染器。
fn rr3_ctl_render(cmd: &str, envelope: &Value) -> Result<String, String> {
    RENDERERS.iter().find(|(name, _)| *name == cmd).map_or_else(
        // COMMANDS 白名单已把 cmd 限定在九者之内；其余到这里必有 result（不会发生）
        || Err(format!("{cmd}: 应答形状意外（无 result 也无 error）")),
        |(_, render)| render(envelope),
    )
}

/// 一次完整往返：连接 → 发请求帧 → 收应答帧 → 解析 JSON 信封（result 或 error 原样带回）
#[cfg(unix)]
fn rr3_ctl_query(bus: &str, method: &str, params: &Value) -> Result<Value, String> {
    use std::io::Write as _;

    let mut stream = rr3_ctl_connect(bus)?;
    let frame = rr3_ctl_frame(method, params);
    // 整帧一次 write_all（rr3_frame_write 的口径），不按字段分次写
    rr_ipc::rr3_frame_write(&mut stream, &frame).map_err(|e| format!("写帧失败: {e:?}"))?;
    let _ = std::io::stdout().flush();
    rr3_ctl_reply(&mut stream)
}

/// 控制连接：连不上/设读超时失败都点名（rrd 在跑吗？--bus-path 对吗？）。
#[cfg(unix)]
fn rr3_ctl_connect(bus: &str) -> Result<std::os::unix::net::UnixStream, String> {
    use std::path::Path;

    let stream = rr_ipc::Rr3UdsListener::rr3_connect(Path::new(bus))
        .map_err(|e| format!("连接 {bus} 失败: {e}（rrd 在跑吗？--bus-path 对吗？）"))?;
    stream
        .set_read_timeout(Some(RR3_CTL_READ_TIMEOUT))
        .map_err(|e| format!("设读超时失败: {e}"))?;
    Ok(stream)
}

/// 请求帧组包（dst=rrd、src_task=0、载荷 CRC 与体一致）。
#[cfg(unix)]
fn rr3_ctl_frame(method: &str, params: &Value) -> rr_ipc::Rr3Frame {
    use rr_ipc::{opcode, rr3_body_encode, Rr3Frame, Rr3Header, Rr3PayloadType};

    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
        .to_string()
        .into_bytes();
    let payload = rr3_body_encode(Rr3PayloadType::Request, &body);
    Rr3Frame {
        header: Rr3Header {
            opcode: opcode::SEND,
            flags: 0,
            trace_id: 0,
            // 契约规定 CLOCK_REALTIME 纳秒（envelope.schema.json offset 16）
            timestamp_ns: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0),
            src_task: RR3_CTL_SRC_TASK,
            dst_task: rr_bus::RR3_TASK_RRD,
            payload_len: payload.len() as u32,
            // 载荷 CRC32 必须与体一致（线上完整性判据；发送路径另会复算，值同）
            payload_crc32: rr_ipc::rr3_crc32(&payload),
        },
        payload,
    }
}

/// 收一帧应答：前缀分流 + 必须 Response + 体解析成 JSON。
#[cfg(unix)]
fn rr3_ctl_reply(stream: &mut std::os::unix::net::UnixStream) -> Result<Value, String> {
    use rr_ipc::Rr3PayloadType;

    let reply = rr_ipc::rr3_frame_read(stream)
        .map_err(|e| format!("读应答失败（{RR3_CTL_READ_TIMEOUT:?} 内无帧或对端断开）: {e:?}"))?;
    let (ty, body) = rr_ipc::rr3_body_split(&reply.payload)
        .map_err(|e| format!("应答 payload 前缀非法: {e:?}"))?;
    if ty != Rr3PayloadType::Response {
        return Err(format!("应答 payload 类型 {ty:?} 不是 Response"));
    }
    serde_json::from_slice(&body).map_err(|e| format!("应答体不是合法 JSON: {e}"))
}

/// 非 Unix 平台的编译面（④ 步只 `cargo check`）：UDS 是 Unix 专属
#[cfg(not(unix))]
fn rr3_ctl_query(_bus: &str, _method: &str, _params: &Value) -> Result<Value, String> {
    Err("UDS 总线仅在 Unix 可用".to_string())
}

mod ota;
pub use ota::rr3_ota_run;

mod render;
use render::{
    format_cfg, format_counters, format_health, format_logs, format_ota, format_reboot,
    format_status,
};

mod surface;
use surface::{format_contracts, format_wiring};

#[cfg(test)]
mod tests;
