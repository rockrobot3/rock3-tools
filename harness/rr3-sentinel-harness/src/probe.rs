// SPDX-License-Identifier: Apache-2.0
//! 健康探测与断言：帧形状门、round-trip 与 parity 对拍。
//!
//! 分层（2026-11-30 批402）：`up` = 上行帧形状门与对侧应答构造；`live` = 在线
//! 探测会话（round-trip / parity 的收发与裁决）。本文件只做门面与再导出——调用方
//! 路径 `crate::probe::{…}` 不变。

mod live;
mod up;

pub(super) use live::{rr3_parity_judge, rr3_parity_wait, rr3_rt_checks};
pub(super) use up::{heartbeat_reply, parse_upstream, register_reply, rr3_recv_frame, Rr3UpMsg};
// 这四件只被 `tests`（cfg(test)）消费：非测试构建里若照常再导出，clippy 会按
// unused_imports 判红（2026-11-30 批402 首推实证）。用 cfg(test) 把"测试可见面"
// 写明，而不是 allow 掉告警。
#[cfg(test)]
pub(super) use up::{parity_expect_json, parity_first_diff, parity_request, round_trip_request};
