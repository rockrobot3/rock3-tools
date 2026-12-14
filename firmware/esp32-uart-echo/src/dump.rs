// SPDX-License-Identifier: Apache-2.0
//! 启动 dump：与宿主 ipct003_dump 七行逐字节同构，供 golden 对拍。

use esp_hal::{uart::UartTx, Blocking};

use rr_ipc::{rr3_golden_frame, RR3_CONTRACT_SCHEMA_VERSION, RR3_GOLDEN_BODIES, RR3_GOLDEN_HDR};

use crate::console::Hex;

pub(crate) fn boot_dump(mut console: &mut UartTx<'_, Blocking>) {
    log!(
        &mut console,
        "esp32-uart-echo ready (uart2 gpio16/17 115200) — xtensa runtime dump follows"
    );
    // [1] header：golden 头单点（payload_len=96，不带 payload），与 ipct003_dump 同源
    log!(&mut console, "header {}", Hex(&RR3_GOLDEN_HDR.to_bytes()));
    // [2-6] 五种 payload 类型各一整帧——体为定长定值字节（字面量，无任何运行期来源）
    for (name, ty, body) in RR3_GOLDEN_BODIES {
        log!(&mut console, "{name} {}", Hex(&rr3_golden_frame(ty, body)));
    }
    // [7] version：把契约 schema 版本带进对拍，防两侧各编旧版契约互相对上
    log!(&mut console, "version {RR3_CONTRACT_SCHEMA_VERSION}");
}
