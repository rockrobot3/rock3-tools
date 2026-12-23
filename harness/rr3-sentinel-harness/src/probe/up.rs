// SPDX-License-Identifier: Apache-2.0
//! 上行帧形状门与对侧应答构造：dst / payload 前缀 / JSON-RPC 三道门，收帧与还原的
//! 退出式辅助，以及注册、心跳、round-trip、parity 四种下行帧和 parity 期望形状的
//! 对拍原语。这里只写"线上形状"，探测节奏与裁决在 `live`。

use rr_core::control::parity::{Rr3ParityOutputs, RR3_PARITY_VERSION};
use rr_core::{rr3_frame_compose, RR3_TASK_RRD, RR3_TRACE_ID_DIRECT};
use rr_ipc::transport::uart::Rr3UartConn;
use rr_ipc::transport::Rr3TransportConn;
use rr_ipc::{opcode, rr3_body_encode, rr3_body_split, Rr3Frame, Rr3FrameBuf, Rr3PayloadType};
use serde_json::{json, Value};

use crate::{HARNESS_TASK, PARITY_CALL_ID, ROUND_TRIP_ID};

/// 组一帧 rrd 位形的下行帧（SEND、直连 trace、时间戳入参注入）。src 由调用方给：
/// rrd 自答的应答帧（注册/心跳）src=rrd；`rr3.call` 转发帧按 M3 语义 src=调用方
/// task（conn.rs rr3_route_call：转发时改写 src=调用方、trace_id=调用方）——
/// harness 扮 rrd 就得扮全，下行点名 src=本 harness 的 task，哨兵应答若错把
/// dst 写成调用方 task，本件的 dst 门（parse_upstream）当场点名——E6 彩排实锤
/// 的盲区（原 src 恒为 1，reply dst=1 恰好蒙混过门）由此变红。
fn bus_frame(
    ty: Rr3PayloadType,
    src_task: u64,
    dst_task: u64,
    body: Value,
    now_ns: u64,
) -> Rr3Frame {
    rr3_frame_compose(
        opcode::SEND,
        0,
        RR3_TRACE_ID_DIRECT,
        now_ns,
        src_task,
        dst_task,
        rr3_body_encode(ty, body.to_string().as_bytes()),
    )
}

/// 上行帧拆解结果（批878：五元组收结构体——签名不再触发
/// `clippy::type_complexity`，字段名让两个调用点自解释）。
#[derive(Debug)]
pub(crate) struct Rr3UpMsg {
    pub(crate) ty: Rr3PayloadType,
    pub(crate) id: u64,
    pub(crate) method: Option<String>,
    pub(crate) params: Value,
    /// 完整 JSON 体（round-trip 断言用；`params` 是其中的子对象）
    pub(crate) body: Value,
}

/// 拆上行帧 → 类型 / RPC id / method / params / 完整体。
/// 形状不符即点名（rrd 握手门序同款：dst 门 / 前缀门 / jsonrpc 门 / id 门）。
/// method 为 `None`：Response 帧合法无 method（round-trip 应答即此形状）；
/// Request 必有——调用方按 ty 各自断言（批D1 板上实测修正：原强制门误杀 Response）。
pub(crate) fn parse_upstream(frame: Rr3Frame) -> Result<Rr3UpMsg, String> {
    rr3_up_dst_ok(&frame)?;
    let (ty, v) = rr3_upstream_value(&frame.payload)?;
    let (id, method, params) = rr3_upstream_rpc(&v)?;
    Ok(Rr3UpMsg {
        ty,
        id,
        method,
        params,
        body: v,
    })
}

/// dst 门：上行帧必须寄给 rrd。
fn rr3_up_dst_ok(frame: &Rr3Frame) -> Result<(), String> {
    if frame.header.dst_task != RR3_TASK_RRD {
        return Err(format!(
            "dst_task 必须为 {RR3_TASK_RRD}（rrd），收到 {}",
            frame.header.dst_task
        ));
    }
    Ok(())
}

/// payload 拆前缀 + 解析 JSON 体。
fn rr3_upstream_value(payload: &[u8]) -> Result<(Rr3PayloadType, Value), String> {
    let (ty, body) = rr3_body_split(payload).map_err(|e| format!("payload 前缀非法: {e:?}"))?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| format!("体非 JSON: {e}"))?;
    Ok((ty, v))
}

/// JSON-RPC 信封门：jsonrpc 版本 + id（无符号整数）；method/params 原样取出。
fn rr3_upstream_rpc(v: &Value) -> Result<(u64, Option<String>, Value), String> {
    rr3_rpc_version_ok(v)?;
    let Some(id) = v.get("id").and_then(Value::as_u64) else {
        return Err("缺 id（要求无符号整数）".into());
    };
    Ok((id, rr3_rpc_method(v), rr3_rpc_params(v)))
}

/// method 原件（Response 帧合法无 method）。
fn rr3_rpc_method(v: &Value) -> Option<String> {
    v.get("method").and_then(Value::as_str).map(str::to_string)
}

/// params 原件（缺省 Null）。
fn rr3_rpc_params(v: &Value) -> Value {
    v.get("params").cloned().unwrap_or(Value::Null)
}

/// JSON-RPC 版本门。
fn rr3_rpc_version_ok(v: &Value) -> Result<(), String> {
    if v.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err("jsonrpc 必须等于 \"2.0\"".into());
    }
    Ok(())
}

/// 注册应答（rrd rr3_handshake 同款：Response + id 回显 + result.src_task）。
pub(crate) fn register_reply(id: u64, task: u64, now_ns: u64) -> Rr3Frame {
    bus_frame(
        Rr3PayloadType::Response,
        RR3_TASK_RRD,
        task,
        json!({"jsonrpc": "2.0", "id": id, "result": {"src_task": task}}),
        now_ns,
    )
}

/// 心跳应答（rrd D-6 Kept/Promoted 同款：OK + {"beat": "accepted"}）。
pub(crate) fn heartbeat_reply(id: u64, task: u64, now_ns: u64) -> Rr3Frame {
    bus_frame(
        Rr3PayloadType::Response,
        RR3_TASK_RRD,
        task,
        json!({"jsonrpc": "2.0", "id": id, "result": {"beat": "accepted"}}),
        now_ns,
    )
}

/// round-trip 下行请求（rrd rr3.call 转发同款形状：Request + params{topic,args}）。
pub(crate) fn round_trip_request(task: u64, now_ns: u64) -> Rr3Frame {
    bus_frame(
        Rr3PayloadType::Request,
        HARNESS_TASK,
        task,
        json!({"jsonrpc": "2.0", "id": ROUND_TRIP_ID, "method": "rr3.call",
               "params": {"topic": "rr3-sentinel/diag/probe", "args": {"ping": "pong"}}}),
        now_ns,
    )
}

/// parity 下行请求（批G ④）：同款 rr3.call 形状点名 diag/parity——method 不改写
/// 是 rrd 转发的实锤形状（conn.rs rr3_route_call 原样 body），不是"method=主题名"。
pub(crate) fn parity_request(task: u64, now_ns: u64) -> Rr3Frame {
    bus_frame(
        Rr3PayloadType::Request,
        HARNESS_TASK,
        task,
        json!({"jsonrpc": "2.0", "id": PARITY_CALL_ID, "method": "rr3.call",
               "params": {"topic": "rr3-sentinel/diag/parity", "args": {}}}),
        now_ns,
    )
}

/// parity 输出 → 板侧同形状 JSON（哨兵 parity_result_json 的宿主镜像，逐字段
/// 同名同型——两端的比较基准就是"同一形状下的逐值相等"）。
pub(crate) fn parity_expect_json(o: &Rr3ParityOutputs) -> Value {
    json!({
        "v": RR3_PARITY_VERSION,
        "rate": o.rate,
        "low": o.low,
        "sat": o.sat,
        "plan": o.plan,
        "wsat": o.wsat,
        "rhz": o.rhz,
        "clamp": o.clamp,
    })
}

/// 板回 JSON 逐字段点名差分：返回首个不匹配/缺字段的说明（全等则 None）。
pub(crate) fn parity_first_diff(board: &Value, expect: &Value) -> Option<String> {
    ["v", "rate", "low", "sat", "plan", "wsat", "rhz", "clamp"]
        .iter()
        .find_map(|key| parity_key_diff(board, expect, key))
}

/// 单字段差异（`None` = 该字段一致）。
fn parity_key_diff(board: &Value, expect: &Value, key: &str) -> Option<String> {
    match (board.get(key), expect.get(key)) {
        (Some(b), Some(e)) => (b != e).then(|| format!("字段 {key} 不一致：板={b} 期望/宿主={e}")),
        (None, _) => Some(format!("板回缺字段 {key}")),
        (_, None) => Some(format!("期望侧缺字段 {key}（形状漂移？）")),
    }
}

/// 收一帧或点名退出（读取/还原失败按调用方给定文案 FAIL 并 exit 1）。
pub(crate) fn rr3_recv_frame(conn: &mut Rr3UartConn, on_recv: &str, on_parse: &str) -> Rr3Frame {
    let buf = rr3_recv_buf(conn, on_recv);
    rr3_frame_parse(buf, on_parse)
}

/// 收一帧裸帧；读取失败按 `on_recv` 点名后退出 1。
fn rr3_recv_buf(conn: &mut Rr3UartConn, on_recv: &str) -> Rr3FrameBuf {
    match conn.rr3_recv_buf() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{on_recv}: {e:?}");
            std::process::exit(1);
        }
    }
}

/// 还原一帧（失败点名后退出 1）。
fn rr3_frame_parse(buf: Rr3FrameBuf, on_parse: &str) -> Rr3Frame {
    match Rr3Frame::try_from(buf) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{on_parse}: {e:?}");
            std::process::exit(1);
        }
    }
}
