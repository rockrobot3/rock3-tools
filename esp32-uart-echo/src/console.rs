// SPDX-License-Identifier: Apache-2.0
//! 控制台输出面（UART0）：写全、格式化日志与 hex 显示，供 dump/echo 共用。

use esp_hal::{uart::UartTx, Blocking};

// ---------------------------------------------------------------------------
// 控制台日志（UART0，devkit USB ↔ CP2102 ↔ 宿主 monitor）与链路（UART2，runbook ①）
// ---------------------------------------------------------------------------

pub(crate) fn write_all(u: &mut UartTx<'_, Blocking>, mut data: &[u8]) -> Result<(), ()> {
    while !data.is_empty() {
        match u.write(data) {
            Ok(0) => return Err(()),
            Ok(n) => data = &data[n..],
            Err(_) => return Err(()),
        }
    }
    u.flush().map_err(|_| ())
}

/// 写入期引用与 UART 自身生命周期解绑（&mut 对 UartTx<'u> 不变，强绑同名
/// 生命周期会让调用方 reborrow 失败——报错现场实证）。
struct UartWriter<'w, 'u> {
    u: &'w mut UartTx<'u, Blocking>,
}

impl core::fmt::Write for UartWriter<'_, '_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        write_all(self.u, s.as_bytes()).map_err(|_| core::fmt::Error)
    }
}

pub(crate) fn logk(u: &mut UartTx<'_, Blocking>, args: core::fmt::Arguments) {
    let mut w = UartWriter { u };
    let _ = core::fmt::write(&mut w, args);
    let _ = core::fmt::write(&mut w, format_args!("\r\n"));
}

/// hex 小写显示（dump 行与对拍脚本都吃小写 hex）
pub(crate) struct Hex<'a>(pub(crate) &'a [u8]);

impl core::fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for b in self.0 {
            write!(f, "{:02x}", b)?;
        }
        Ok(())
    }
}
