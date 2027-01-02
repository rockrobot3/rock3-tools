// SPDX-License-Identifier: Apache-2.0
//! 板侧鉴权门（R4-e）：会话 Cookie 优先（POST 另验 `X-RR3-CSRF`），否则走
//! `X-RR3-Token` / body token 机器面（恒时比较 + 5 次/60s 锁，锁定期间正确令牌
//! 同样 429 不绕过）。会话无效不回退计数，只走令牌面。

use super::req::{resp_403, resp_429, resp_err};
use super::*;
use crate::httpd::audit::rr3_audit_push;
use crate::httpd::session::{rr3_cookie_sid, rr3_csrf_ok, rr3_sess_find};
use crate::log::rr3_warn;
use esp_idf_sys::{esp_timer_get_time, httpd_req_get_hdr_value_str};

/// 读请求头字符串（上限 `cap`；缺失/非 UTF-8 → None）。
///
/// # Safety: req 为有效请求指针；`httpd_req_get_hdr_value_str` 只读请求头。
unsafe fn req_hdr_str(req: *mut httpd_req_t, name: &std::ffi::CStr, cap: usize) -> Option<String> {
    let mut buf = vec![0u8; cap];
    if httpd_req_get_hdr_value_str(req, name.as_ptr(), buf.as_mut_ptr() as *mut _, buf.len())
        != ESP_OK
    {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end]).ok().map(str::to_string)
}

/// 读口/写口令牌（`X-RR3-Token`）。
///
/// # Safety: 同 [`req_hdr_str`]。
pub(super) unsafe fn req_hdr_token(req: *mut httpd_req_t) -> Option<String> {
    req_hdr_str(req, c"X-RR3-Token", 128)
}

/// 写口 CSRF 头（`X-RR3-CSRF`）。
///
/// # Safety: 同 [`req_hdr_str`]。
unsafe fn req_hdr_csrf(req: *mut httpd_req_t) -> Option<String> {
    req_hdr_str(req, c"X-RR3-CSRF", 64)
}

/// 会话 sid（`Cookie: rr3_board_sid=...`）。
///
/// # Safety: 同 [`req_hdr_str`]。
pub(super) unsafe fn req_cookie_sid(req: *mut httpd_req_t) -> Option<String> {
    let raw = req_hdr_str(req, c"Cookie", 256)?;
    rr3_cookie_sid(&raw)
}

/// 单调秒（`esp_timer_get_time` µs → s；只作限速窗口/会话时基）。
pub(super) fn rr3_auth_now() -> u64 {
    // SAFETY: 无参只读 IDF 时钟，任意上下文可调用。
    unsafe { esp_timer_get_time() }.unsigned_abs() / 1_000_000
}

/// 会话面校验：有效会话直接放行，POST 另验 CSRF；返回 None=放行、Some=拒绝码。
///
/// # Safety: req 为有效请求指针；只读请求头。
unsafe fn rr3_sess_gate(
    req: *mut httpd_req_t,
    name: &str,
    sess: &crate::httpd::session::Rr3Sess,
) -> Option<i32> {
    if req_method(req) != "POST" {
        return None;
    }
    let got = req_hdr_csrf(req);
    if rr3_csrf_ok(&sess.csrf, got.as_deref()) {
        return None;
    }
    rr3_warn("periph", &format!("{name} 拒收：会话 CSRF 缺失或不匹配"));
    rr3_audit_push("board.csrf.deny", false);
    Some(resp_403(req, "csrf token missing or invalid"))
}

/// 鉴权单点（R4-e）：会话 Cookie → 令牌头/body token；会话 POST 必须 CSRF。
///
/// # Safety: req 为有效请求指针；仅读请求头并写 401/403/429 应答。
pub(super) unsafe fn rr3_auth_gate(
    req: *mut httpd_req_t,
    name: &str,
    body: Option<&[u8]>,
) -> Option<i32> {
    if let Some(sid) = req_cookie_sid(req) {
        let Some(sess) = rr3_sess_find(&sid, rr3_auth_now()) else {
            rr3_warn("periph", &format!("{name} 拒收：会话缺失或已过期"));
            return Some(resp_err(
                req,
                httpd_err_code_t_HTTPD_401_UNAUTHORIZED,
                b"session expired\0",
            ));
        };
        return rr3_sess_gate(req, name, &sess);
    }
    let hdr = req_hdr_token(req);
    let body_tok = body.and_then(rr3_body_token);
    let token = hdr.as_deref().or(body_tok.as_deref());
    match rr3_auth_check(token, rr3_auth_now()) {
        Rr3AuthRes::Ok => None,
        Rr3AuthRes::Locked => {
            rr3_warn(
                "periph",
                &format!("{name} 拒收：令牌错误次数达阈值，锁定 {RR3_AUTH_WIN_SECS}s"),
            );
            Some(resp_429(req, "too many auth failures"))
        }
        Rr3AuthRes::Deny => {
            rr3_warn("periph", &format!("{name} 拒收：admin token 缺失或错误"));
            Some(resp_err(
                req,
                httpd_err_code_t_HTTPD_401_UNAUTHORIZED,
                b"admin token missing or invalid\0",
            ))
        }
    }
}
