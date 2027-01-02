// SPDX-License-Identifier: Apache-2.0
//! pi 板侧日志门面最小实现：承接跨档共享件（rail_cal）的 `crate::log::rr3_warn`。
//!
//! 共享纯逻辑件用 `crate::log` 约定注入日志出口；ESP 档由 esp32-periph-base 的
//! facade 提供（uptime/脱敏/持久环），Pi 档此处只做最小宿主输出，不复制共享逻辑。

pub(crate) fn rr3_warn(component: &str, msg: &str) {
    eprintln!("[{component}] {msg}");
}
