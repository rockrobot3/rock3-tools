// SPDX-License-Identifier: Apache-2.0
//! 板端配网页（S36-5 / P-08 / R4-e 重建）：页面与脚本样式为构建产物，单一真值
//! 由 `ci/platform/panel-frontend-build.py --carrier board` 从共享前端源码生成到
//! crate 根 `web/{index.html,app.js,app.css}`，本模块只 `include_str!` 编入。
//! 页面走令牌登录换 HttpOnly 会话 + 写口 CSRF，状态单请求退避；板侧路由全集以
//! `RR3_BOARD_ROUTES` 为真值（含会话/审计/静态资源端点）。

pub(crate) const RR3_BOARD_INDEX_HTML: &str = include_str!("../../web/index.html");
pub(crate) const RR3_BOARD_APP_JS: &str = include_str!("../../web/app.js");
pub(crate) const RR3_BOARD_APP_CSS: &str = include_str!("../../web/app.css");
