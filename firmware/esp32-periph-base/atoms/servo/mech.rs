// SPDX-License-Identifier: Apache-2.0
//! servo 原子件 · esp32 侧装配壳：共享核心 `core.rs`（行程/换算/拒收）与板侧扩展
//! `ext.rs`（规范角/扫描/WANDER）同源装配，pi 只引入 `core.rs`（测试构建引入 ext）。

#[path = "core.rs"]
mod core;
pub(crate) use core::*;

#[path = "ext.rs"]
mod ext;
pub(crate) use ext::*;
