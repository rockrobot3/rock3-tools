// SPDX-License-Identifier: Apache-2.0
//! 在线探测会话：round-trip 与 parity 的收发、逐帧裁决与结果汇总。帧形状门与
//! 下行帧构造在 `up`；本文件只写"等到什么、怎么判、怎么记账"。

use std::time::Instant;

use rr_core::control::parity::{rr3_parity_run, RR3_PARITY_EXPECTED, RR3_PARITY_VERSION};
use rr_ipc::transport::uart::Rr3UartConn;
use rr_ipc::transport::Rr3TransportConn;
use rr_ipc::{Rr3Frame, Rr3FrameBuf, Rr3PayloadType};
use serde_json::Value;

use super::up::{
    parity_expect_json, parity_first_diff, parity_request, parse_upstream, round_trip_request,
};
use crate::report::rr3_tally;
use crate::{HARNESS_TASK, PARITY_CALL_ID, ROUND_TRIP_ID};

/// round-trip 单帧判定（命中 / 心跳跳过 / 终态失败；失败已在此点名）。
enum RtFrame {
    Hit { echo_ok: bool },
    Skip,
    Fail,
}

/// 单帧 verdict：echo 语义判据＝哨兵把 params 原样回带（result.echo == 发出的 params）。
fn rt_verdict(frame: Rr3Frame) -> RtFrame {
    match parse_upstream(frame) {
        Ok((ty, id, m, _, v)) => rt_frame_kind(ty, id, m.as_deref(), &v),
        Err(e) => {
            eprintln!("FAIL  round-trip 应答畸形: {e}");
            RtFrame::Fail
        }
    }
}

/// 已还原帧归类：命中 / 心跳跳过 / 形状错点名失败。
fn rt_frame_kind(ty: Rr3PayloadType, id: u64, m: Option<&str>, v: &Value) -> RtFrame {
    if ty == Rr3PayloadType::Response && id == ROUND_TRIP_ID {
        return RtFrame::Hit {
            echo_ok: rt_echo_ok(v),
        };
    }
    if ty == Rr3PayloadType::Request {
        return RtFrame::Skip; // 心跳并发到达，跳过再等
    }
    rt_shape_fail(ty, id, m)
}

/// 既非命中亦非跳过：形状错点名后记失败。
fn rt_shape_fail(ty: Rr3PayloadType, id: u64, m: Option<&str>) -> RtFrame {
    eprintln!(
        "FAIL  round-trip 应答形状错: {ty:?}/id={id}/{}",
        m.unwrap_or("-")
    );
    RtFrame::Fail
}

/// echo 对拍：ping 回 `pong` 且 topic 原样。
fn rt_echo_ok(v: &Value) -> bool {
    v.pointer("/result/echo/args/ping").and_then(Value::as_str) == Some("pong")
        && v.pointer("/result/echo/topic").and_then(Value::as_str)
            == Some("rr3-sentinel/diag/probe")
}

/// 收一帧并还原；读/还原失败点名后回 `None`。
fn rt_recv(conn: &mut Rr3UartConn) -> Option<Rr3Frame> {
    let buf = rt_buf(conn)?;
    rt_parse(buf)
}

/// round-trip 应答读一帧（读失败点名后回 `None`）。
fn rt_buf(conn: &mut Rr3UartConn) -> Option<Rr3FrameBuf> {
    match conn.rr3_recv_buf() {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("FAIL  round-trip 应答读取失败: {e:?}");
            None
        }
    }
}

/// 裸帧还原（还原失败点名后回 `None`）。
fn rt_parse(buf: Rr3FrameBuf) -> Option<Rr3Frame> {
    match Rr3Frame::try_from(buf) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("FAIL  round-trip 应答还原失败: {e:?}");
            None
        }
    }
}

/// ③ round-trip：下行 rr3.call → Response id 回显 + result.echo 原样回带。
/// 返回 (应答到达, echo 对拍通过, 耗时 ms)。
fn rr3_round_trip(conn: &mut Rr3UartConn, now_ns: &dyn Fn() -> u64) -> (bool, bool, u128) {
    rr3_rt_send(conn, now_ns);
    let rt_start = Instant::now();
    let (rt_ok, rt_echo_ok) = rr3_rt_scan(conn);
    (rt_ok, rt_echo_ok, rt_start.elapsed().as_millis())
}

/// 逐帧等命中：Hit 记结果收兵，Skip 继续等，Fail 收兵。
fn rr3_rt_scan(conn: &mut Rr3UartConn) -> (bool, bool) {
    while let Some(frame) = rt_recv(conn) {
        match rt_verdict(frame) {
            RtFrame::Hit { echo_ok } => return (true, echo_ok),
            RtFrame::Skip => continue,
            RtFrame::Fail => break,
        }
    }
    (false, false)
}

/// round-trip 请求写出（失败即点名退场）。
fn rr3_rt_send(conn: &mut Rr3UartConn, now_ns: &dyn Fn() -> u64) {
    let req = round_trip_request(HARNESS_TASK, now_ns());
    if let Err(e) = Rr3FrameBuf::try_from(&req).and_then(|b| conn.rr3_send_buf(b)) {
        eprintln!("FAIL  round-trip 请求写出失败: {e:?}");
        std::process::exit(1);
    }
}

/// ④ parity 应答等待：返回 (板回 result, 耗时 ms)。
pub(crate) fn rr3_parity_wait(
    conn: &mut Rr3UartConn,
    now_ns: &dyn Fn() -> u64,
) -> (Option<Value>, u128) {
    let req = parity_request(HARNESS_TASK, now_ns());
    if let Err(e) = Rr3FrameBuf::try_from(&req).and_then(|b| conn.rr3_send_buf(b)) {
        eprintln!("FAIL  parity 请求写出失败: {e:?}");
        std::process::exit(1);
    }
    let parity_start = Instant::now();
    let board_parity = rr3_parity_recv(conn);
    (board_parity, parity_start.elapsed().as_millis())
}

/// parity 应答收帧（读到 id 匹配的 Response 为止；并发心跳 Request 跳过再等；
/// 读取/还原/形状/畸形违约点名后返回 None——此面不 exit，交由判据面记 FAIL）。
fn rr3_parity_recv(conn: &mut Rr3UartConn) -> Option<Value> {
    while let Some(frame) = rr3_parity_frame(conn) {
        match rr3_parity_verdict(frame) {
            Rr3ParityStep::Hit(v) => return v,
            Rr3ParityStep::Skip => continue,
            Rr3ParityStep::Fail => return None,
        }
    }
    None
}

/// parity 单帧读取与还原（失败点名后返回 None——此面不 exit）。
fn rr3_parity_frame(conn: &mut Rr3UartConn) -> Option<Rr3Frame> {
    let buf = rr3_parity_buf(conn)?;
    rr3_parity_parse(buf)
}

/// parity 应答读一帧（读失败点名后回 `None`——此面不 exit）。
fn rr3_parity_buf(conn: &mut Rr3UartConn) -> Option<Rr3FrameBuf> {
    match conn.rr3_recv_buf() {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("FAIL  parity 应答读取失败: {e:?}");
            None
        }
    }
}

/// parity 裸帧还原（还原失败点名后回 `None`——此面不 exit）。
fn rr3_parity_parse(buf: Rr3FrameBuf) -> Option<Rr3Frame> {
    match Rr3Frame::try_from(buf) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("FAIL  parity 应答还原失败: {e:?}");
            None
        }
    }
}

/// parity 单帧裁决：id 匹配 Response = 命中；并发心跳 Request = 跳过；其余点名即失败。
enum Rr3ParityStep {
    Hit(Option<Value>),
    Skip,
    Fail,
}

fn rr3_parity_verdict(frame: Rr3Frame) -> Rr3ParityStep {
    let Some((ty, id, m, _, v)) = rr3_parity_parsed(frame) else {
        return Rr3ParityStep::Fail;
    };
    rr3_parity_step(ty, id, m, &v)
}

/// 已拆帧归类：命中 / 心跳跳过 / 形状错。
fn rr3_parity_step(ty: Rr3PayloadType, id: u64, m: Option<String>, v: &Value) -> Rr3ParityStep {
    if ty == Rr3PayloadType::Response && id == PARITY_CALL_ID {
        return Rr3ParityStep::Hit(v.get("result").cloned());
    }
    if ty == Rr3PayloadType::Request {
        return Rr3ParityStep::Skip;
    }
    rr3_parity_shape(ty, id, m)
}

/// 拆帧；畸形即点名（本次裁决记 Fail）。
fn rr3_parity_parsed(
    frame: Rr3Frame,
) -> Option<(Rr3PayloadType, u64, Option<String>, Value, Value)> {
    match parse_upstream(frame) {
        Ok(t) => Some(t),
        Err(e) => {
            eprintln!("FAIL  parity 应答畸形: {e}");
            None
        }
    }
}

/// 既非命中亦非跳过：形状错点名后记 Fail。
fn rr3_parity_shape(ty: Rr3PayloadType, id: u64, m: Option<String>) -> Rr3ParityStep {
    eprintln!(
        "FAIL  parity 应答形状错: {ty:?}/id={id}/{}",
        m.as_deref().unwrap_or("-")
    );
    Rr3ParityStep::Fail
}

/// ④ 三方两腿对拍：板回向量在册 / 契约腿（宿主 runner == 期望）/ 确定性腿
/// （板 == 宿主 runner，bit-for-bit）。返回 FAIL 数。
pub(crate) fn rr3_parity_judge(board_parity: Option<&Value>, parity_ms: u128) -> u32 {
    let Some(bv) = board_parity else {
        eprintln!("FAIL  ④ 板回 parity 应答未收到（点名 diag/parity 无应答）");
        return 1;
    };
    rr3_parity_legs(bv, parity_ms)
}

/// 板回后的三条腿：向量在册 / 契约腿 / 确定性腿。返回 FAIL 数。
fn rr3_parity_legs(bv: &Value, parity_ms: u128) -> u32 {
    let mut fail = 0u32;
    fail += rr3_tally(
        bv.get("v").and_then(Value::as_u64) == Some(RR3_PARITY_VERSION as u64),
        &format!(
            "④ 板回 parity 向量在册（v={}，耗时 {parity_ms}ms）",
            RR3_PARITY_VERSION
        ),
    );
    // 契约腿（宿主自证）：runner 与期望向量的一致性漂移在宿主先红。
    let host = parity_expect_json(&rr3_parity_run());
    let expected = parity_expect_json(&RR3_PARITY_EXPECTED);
    fail += rr3_tally(
        host == expected,
        "④ 契约腿：宿主 runner == RR3_PARITY_EXPECTED（手推期望守门）",
    );
    // 确定性腿：板输出 == 宿主 runner（同 runner 同输入，bit-for-bit）。
    let diff = parity_first_diff(bv, &host);
    fail += rr3_tally(
        diff.is_none(),
        &format!(
            "④ 确定性腿：板 == 宿主 runner（xtensa LX6 bit-for-bit）{}",
            diff.map(|d| format!("——{d}")).unwrap_or_default()
        ),
    );
    fail
}

/// ③ round-trip 两项判据：返回 FAIL 数。
pub(crate) fn rr3_rt_checks(conn: &mut Rr3UartConn, now_ns: &dyn Fn() -> u64) -> u32 {
    let (rt_ok, rt_echo_ok, rt_ms) = rr3_round_trip(conn, now_ns);
    rr3_tally(
        rt_ok,
        &format!("③ round-trip 应答（id={ROUND_TRIP_ID} 回显，耗时 {rt_ms}ms）"),
    ) + rr3_tally(rt_echo_ok, "③ result.echo 原样回带（params→echo 逐字对拍）")
}
