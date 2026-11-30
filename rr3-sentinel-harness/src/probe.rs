// SPDX-License-Identifier: Apache-2.0
//! 健康探测与断言：帧形状门、round-trip 与 parity 对拍。
//!
//! 分层（2026-11-30 批402）：`up` = 上行帧形状门与对侧应答构造；`live` = 在线
//! 探测会话（round-trip / parity 的收发与裁决）。本文件只做门面与再导出——调用方
//! 路径 `crate::probe::{…}` 不变。

mod live;
mod up;

pub(super) use live::{rr3_parity_judge, rr3_parity_wait, rr3_rt_checks};
pub(super) use up::{
    heartbeat_reply, parity_expect_json, parity_first_diff, parity_request, parse_upstream,
    register_reply, round_trip_request, rr3_recv_frame,
};
