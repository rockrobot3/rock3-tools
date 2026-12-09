// SPDX-License-Identifier: Apache-2.0
//! 启动 dump：与宿主 ipct003_dump 七行逐字节同构，供 golden 对拍。

use esp_hal::{uart::UartTx, Blocking};

use rr_ipc::{
    opcode, rr3_body_encode, rr3_header_encode, Rr3Header, Rr3PayloadType,
    RR3_CONTRACT_SCHEMA_VERSION, RR3_IPC_HDR_SIZE,
};

use crate::console::Hex;

// ---------------------------------------------------------------------------
// 启动 dump：与宿主 ipct003_dump 七行逐字节同构（字段值、行名、顺序全同），
// header 行与 rock3-contracts/wire/golden/event-header-128.hex 直接可比。
// ---------------------------------------------------------------------------

/// dump 头（payload_len=96，与 golden 同一条头）
fn golden_hdr() -> Rr3Header {
    Rr3Header {
        opcode: opcode::SEND,
        flags: 0,
        trace_id: 0x1234_5678,
        timestamp_ns: 100,
        src_task: 7,
        dst_task: 0,
        payload_len: 96,
        // 纯头无载荷：CRC 覆盖载荷，故为 0（与 ipct003_dump 的 golden 行同值）
        payload_crc32: 0,
    }
}

fn frame_bytes(ty: Rr3PayloadType, body: &[u8]) -> alloc::vec::Vec<u8> {
    let payload = rr3_body_encode(ty, body);
    let hdr = Rr3Header {
        opcode: opcode::SEND,
        flags: 0,
        trace_id: 0x1234_5678,
        timestamp_ns: 100,
        src_task: 7,
        dst_task: 0,
        payload_len: payload.len() as u32,
        payload_crc32: 0, // 由 rr3_header_encode 按载荷算出覆盖
    };
    let mut out = alloc::vec::Vec::with_capacity(RR3_IPC_HDR_SIZE + payload.len());
    out.extend_from_slice(&rr3_header_encode(&hdr, &payload));
    out.extend_from_slice(&payload);
    out
}

pub(crate) fn boot_dump(mut console: &mut UartTx<'_, Blocking>) {
    log!(
        &mut console,
        "esp32-uart-echo ready (uart2 gpio16/17 115200) — xtensa runtime dump follows"
    );
    // [1] header：与 golden 同一条头（payload_len=96，不带 payload）
    log!(&mut console, "header {}", Hex(&golden_hdr().to_bytes()));
    // [2-6] 五种 payload 类型各一整帧——体为定长定值字节（字面量，无任何运行期来源）
    log!(
        &mut console,
        "request {}",
        Hex(&frame_bytes(
            Rr3PayloadType::Request,
            b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}"
        ))
    );
    log!(
        &mut console,
        "response {}",
        Hex(&frame_bytes(
            Rr3PayloadType::Response,
            b"{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":\"pong\"}"
        ))
    );
    log!(
        &mut console,
        "event {}",
        Hex(&frame_bytes(
            Rr3PayloadType::Event,
            b"{\"topic\":\"rr3-sim/ping\",\"n\":1}"
        ))
    );
    log!(
        &mut console,
        "stream {}",
        Hex(&frame_bytes(
            Rr3PayloadType::Stream,
            &[0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        ))
    );
    log!(
        &mut console,
        "notification {}",
        Hex(&frame_bytes(
            Rr3PayloadType::Notification,
            b"{\"topic\":\"rr3-sim/beat\",\"seq\":1}"
        ))
    );
    // [7] version：把契约 schema 版本带进对拍，防两侧各编旧版契约互相对上
    log!(&mut console, "version {RR3_CONTRACT_SCHEMA_VERSION}");
}
