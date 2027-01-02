// SPDX-License-Identifier: Apache-2.0
//! HTTP 原语（批896 自 `serve.rs` 按职责拆出）：统一错误/JSON 应答、有界 body
//! 收（Content-Length 上界 + 分段循环）、URI/method 归一。endpoint 处理臂与
//! 注册面在父模块；本册只回答"一次 httpd 回调怎么读请求、怎么回响应"。

use super::*;
use crate::log::rr3_warn;

/// 统一错误应答（`msg` 须含 NUL 结尾；文案由调用点给，逐字保留语义）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(super) unsafe fn resp_err(
    req: *mut httpd_req_t,
    code: httpd_err_code_t,
    msg: &'static [u8],
) -> i32 {
    httpd_resp_send_err(req, code, msg.as_ptr() as *const _)
}

/// 429 应答（IDF v5.2.2 的 `httpd_err_code_t` 无 429 枚举，自定义状态行）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(super) unsafe fn resp_429(req: *mut httpd_req_t, msg: &'static str) -> i32 {
    httpd_resp_set_status(req, c"429 Too Many Requests".as_ptr());
    httpd_resp_set_type(req, c"text/plain".as_ptr());
    httpd_resp_send(req, msg.as_ptr() as *const _, msg.len() as _)
}

/// 403 应答（会话 CSRF 缺失/不匹配；IDF 枚举缺 403 时用状态行直写）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(super) unsafe fn resp_403(req: *mut httpd_req_t, msg: &'static str) -> i32 {
    httpd_resp_set_status(req, c"403 Forbidden".as_ptr());
    httpd_resp_set_type(req, c"text/plain".as_ptr());
    httpd_resp_send(req, msg.as_ptr() as *const _, msg.len() as _)
}

/// 写 Set-Cookie 头（会话 HttpOnly + SameSite=Strict；值须已转义）。
///
/// 返回的 `CString` 必须由调用方持有到响应发送完成：IDF `httpd_resp_set_hdr`
/// 只保存指针、不拷贝值（esp_http_server/src/httpd_txrx.c），提前 drop 会让
/// 发送阶段读到悬空内存，Set-Cookie 变成乱码、会话无法建立。
///
/// # Safety: req 为有效请求指针；`httpd_resp_set_hdr` 只读 C 串。
pub(super) unsafe fn resp_cookie(req: *mut httpd_req_t, value: &str) -> Option<std::ffi::CString> {
    let v = std::ffi::CString::new(value).ok()?;
    if httpd_resp_set_hdr(req, c"Set-Cookie".as_ptr(), v.as_ptr()) == ESP_OK {
        Some(v)
    } else {
        None
    }
}

/// JSON 应答（`application/json`；body 由调用点组好，出锁纪律在调用点）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(super) unsafe fn resp_json(req: *mut httpd_req_t, body: &str) -> i32 {
    httpd_resp_set_type(req, c"application/json".as_ptr());
    httpd_resp_send(req, body.as_ptr() as *const _, body.len() as _)
}

/// body 有界收失败面（400 文案细分：上界 vs 收包——原 WifiWrite 逐字保留）。
pub(super) enum BodyErr {
    Bounds,
    Recv,
}

/// 请求 body 有界收：`content_len` 是客户端可控的 Content-Length，超
/// [`RR3_WIFI_BODY_MAX`] 一律不读全（无上限 `vec![0u8; clen]` 在 4MB RAM 板上
/// 即 OOM abort——同网段一个请求打挂 httpd，静态审计 0.0.8b 实锤）。
/// 本轮审计：`httpd_req_recv` 单次返回可短于请求长度（TCP 分段/IDF 收包窗），
/// 原"单次读 + 满长判据"会把弱信号下的分段到达误判成坏包（配置写入随机 400）；
/// 循环读满或 IDF 收包超时（n ≤ 0）才回 Recv。
/// # Safety: req 为有效请求指针；content_len 由 IDF 填，函数按上界收包。
pub(super) unsafe fn req_body_read(req: *mut httpd_req_t) -> Result<Vec<u8>, BodyErr> {
    req_body_read_max(req, RR3_WIFI_BODY_MAX)
}

/// 写口 body 有界收 + 400 统一出口：Bounds/Recv 分别点名并带端点文案（逐字保留）。
///
/// # Safety: 同 [`req_body_read`]。
pub(super) unsafe fn rr3_body_or_400(
    req: *mut httpd_req_t,
    tag: &str,
    bounds: &'static [u8],
    recv: &'static [u8],
) -> Result<Vec<u8>, i32> {
    match req_body_read(req) {
        Ok(b) => Ok(b),
        Err(BodyErr::Bounds) => {
            rr3_warn(
                "periph",
                &format!("写口 {tag} 拒收：body 空或超 {RR3_WIFI_BODY_MAX}B"),
            );
            Err(resp_err(
                req,
                httpd_err_code_t_HTTPD_400_BAD_REQUEST,
                bounds,
            ))
        }
        Err(BodyErr::Recv) => {
            rr3_warn("periph", &format!("写口 {tag} 拒收：body 收包不完整"));
            Err(resp_err(req, httpd_err_code_t_HTTPD_400_BAD_REQUEST, recv))
        }
    }
}

/// 有界 body 收（上界按端点给：配网 512B、播放 128KB——同名 `BodyErr` 语义）。
///
/// # Safety: 同 [`req_body_read`]。
pub(super) unsafe fn req_body_read_max(
    req: *mut httpd_req_t,
    max: usize,
) -> Result<Vec<u8>, BodyErr> {
    let clen = (*req).content_len;
    if clen == 0 || clen > max {
        return Err(BodyErr::Bounds);
    }
    let mut buf = vec![0u8; clen];
    let mut got = 0usize;
    while got < buf.len() {
        let n = httpd_req_recv(req, buf[got..].as_mut_ptr() as *mut _, buf.len() - got);
        if n <= 0 {
            return Err(BodyErr::Recv);
        }
        got += n as usize;
    }
    Ok(buf)
}

/// 请求 URI（失败模式不 panic：to_string_lossy 兜非 UTF-8）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(super) unsafe fn req_uri(req: *mut httpd_req_t) -> String {
    std::ffi::CStr::from_ptr((*req).uri.as_ptr())
        .to_string_lossy()
        .into_owned()
}

/// 请求 method 归一（批N14 件二：注册面挂 GET/POST 两行——注册面未挂的 method
/// 判 "?"，路由纯函数必 None fail-closed 404；req.method 是 c_int，绑定常量是
/// http_method=u32——比较处 as i32 对齐）。
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(super) unsafe fn req_method(req: *mut httpd_req_t) -> &'static str {
    // 注册面只挂 GET/POST 两行；词表外判 "?"（查表必不命中 → 404 fail-closed）。
    const WORDS: [(i32, &str); 2] = [
        (http_method_HTTP_GET as i32, "GET"),
        (http_method_HTTP_POST as i32, "POST"),
    ];
    let m = (*req).method;
    WORDS
        .iter()
        .find(|(code, _)| *code == m)
        .map_or("?", |(_, w)| *w)
}
