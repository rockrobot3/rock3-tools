// SPDX-License-Identifier: Apache-2.0
//! 板端配网页（S36-5 对齐 / P-08 读口鉴权）：页面正文单一真值在 crate 根
//! `web/index.html`，本模块 `include_str!` 编入（不再内联 Rust 字符串，便于
//! 编辑器按 HTML 处理与独立审阅）；覆盖板侧 11 条白名单路由
//! （state/health/bindings/wifi/reboot/oled/play/cloud/say/dialog），读口与
//! 写口统一 `X-RR3-Token` 令牌门，写口另带二次确认。
//!
//! 与 host 面板共享的约定面：令牌头名 `X-RR3-Token`、接口前缀 `/api/board/`、
//! 路由白名单 fail-closed 语义；对表门见 `ci/platform/panel-frontend-build.py`
//! （板载页路径 ↔ `RR3_BOARD_ROUTES` 双向等值、共享头名一致、禁越界调 host 路由）。

pub(crate) const RR3_BOARD_INDEX_HTML: &str = include_str!("../../web/index.html");
