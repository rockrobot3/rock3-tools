// SPDX-License-Identifier: Apache-2.0
//! 串口开口单点：首连/重连同走一条写预算纪律。

use rr_ipc::Rr3UartConn;

/// 写侧预算（毫秒；批655）：本件写面只有握手行/`AUDIO OFF` 短行，1s 与 esp32
/// 两处所有者同档。板停读+发送队列满时，缺省阻塞写会把首连握手或收兵 OFF 永久
/// 挂住——首连期看门狗尚未武装、收兵期 `join` 无上界，进程只能被外部杀掉。
const RR3_REC_WRITE_WAIT_MS: u32 = 1000;

/// 开口并定档写预算（首连/重连同款）；失败原样上交，由调用方按各自出口处置
/// （首连 exit 1、重连计失败轮次）。
pub(crate) fn rr3_open_budgeted(device: &str, baud: u32) -> std::io::Result<Rr3UartConn> {
    let mut conn = Rr3UartConn::open_with_baud(std::path::Path::new(device), baud)?;
    conn.rr3_wr_timeout_ms(RR3_REC_WRITE_WAIT_MS);
    Ok(conn)
}
