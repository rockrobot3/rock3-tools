// SPDX-License-Identifier: Apache-2.0
//! 板侧会话 HTTP 臂（R4-e）：登录/注销/状态/审计与静态脚本样式端点。
//! 登录换 HttpOnly 会话 + 返回内存 CSRF；写口由 gate 统一验 CSRF；所有 POST
//! 结果由 dispatch 写入板侧审计环。

use std::sync::{Arc, Mutex};

use super::gate::{req_cookie_sid, rr3_auth_gate, rr3_auth_now};
use super::req::{req_body_read_max, resp_429, resp_cookie, resp_err, resp_json};
use super::*;
use crate::httpd::audit::rr3_audit_json;
use crate::httpd::session::{rr3_sess_drop, rr3_sess_find, rr3_sess_new};
use crate::httpd::{
    rr3_auth_check, rr3_body_token, Rr3AuthRes, RR3_BOARD_APP_CSS, RR3_BOARD_APP_JS,
};
use crate::state::{esp_random_u32, Bus};

/// 登录 body 上界（JSON `{"token":"..."}`）。
const RR3_LOGIN_BODY_MAX: usize = 256;

/// GET /api/board/auth/status——会话态读面（无有效会话仍 200 authenticated:false）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_auth_status(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    let now = rr3_auth_now();
    let sess = req_cookie_sid(req).and_then(|sid| rr3_sess_find(&sid, now));
    let body = match sess {
        Some(s) => serde_json::json!({
            "authenticated": true,
            "csrf": s.csrf,
            "role": "operator",
            "cloud": cfg!(feature = "cloud"),
        }),
        None => serde_json::json!({
            "authenticated": false,
            "csrf": "",
            "role": "operator",
            "cloud": cfg!(feature = "cloud"),
        }),
    };
    resp_json(req, &body.to_string())
}

/// POST /api/board/auth/login——令牌登录：校验经限速门（锁定期间正确令牌同样
/// 429 不绕过），成功建会话并下发 HttpOnly Cookie，返回内存 CSRF。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_login(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read_max(req, RR3_LOGIN_BODY_MAX) else {
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"login body out of bounds or recv failed\0",
        );
    };
    let token = rr3_body_token(&body);
    let now = rr3_auth_now();
    match rr3_auth_check(token.as_deref(), now) {
        Rr3AuthRes::Ok => {
            let sess = rr3_sess_new(now, esp_random_u32);
            let cookie = format!(
                "rr3_board_sid={}; HttpOnly; SameSite=Strict; Path=/",
                sess.sid
            );
            let Some(_cookie_guard) = resp_cookie(req, &cookie) else {
                return resp_err(
                    req,
                    httpd_err_code_t_HTTPD_400_BAD_REQUEST,
                    b"set cookie failed\0",
                );
            };
            let out = serde_json::json!({
                "ok": true,
                "csrf": sess.csrf,
                "role": "operator",
                "cloud": cfg!(feature = "cloud"),
            });
            resp_json(req, &out.to_string())
        }
        Rr3AuthRes::Locked => resp_429(req, "too many auth failures"),
        Rr3AuthRes::Deny => resp_err(
            req,
            httpd_err_code_t_HTTPD_401_UNAUTHORIZED,
            b"admin token missing or invalid\0",
        ),
    }
}

/// POST /api/board/auth/logout——会话注销：清 Cookie（Max-Age=0）并删除服务端会话。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_logout(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "写口 logout", None) {
        return r;
    }
    if let Some(sid) = req_cookie_sid(req) {
        let _ = rr3_sess_drop(&sid);
    }
    let _cookie_guard = resp_cookie(
        req,
        "rr3_board_sid=; Max-Age=0; HttpOnly; SameSite=Strict; Path=/",
    );
    resp_json(req, "{\"ok\":true}")
}

/// GET /api/board/audit——板侧审计环只读回放（需会话或令牌）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_audit(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 audit", None) {
        return r;
    }
    resp_json(req, &rr3_audit_json())
}

/// GET /app.js——板侧面板脚本（共享源码 + board 载体构建产物）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_app_js(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    httpd_resp_set_type(req, c"application/javascript; charset=utf-8".as_ptr());
    httpd_resp_send(
        req,
        RR3_BOARD_APP_JS.as_ptr() as *const _,
        RR3_BOARD_APP_JS.len() as _,
    )
}

/// GET /app.css——板侧面板样式（共享源码 + board 载体构建产物）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_app_css(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    httpd_resp_set_type(req, c"text/css; charset=utf-8".as_ptr());
    httpd_resp_send(
        req,
        RR3_BOARD_APP_CSS.as_ptr() as *const _,
        RR3_BOARD_APP_CSS.len() as _,
    )
}
