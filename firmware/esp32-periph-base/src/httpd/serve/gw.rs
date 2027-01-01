// SPDX-License-Identifier: Apache-2.0
//! 局域网语音网关配置/状态写读面（classic voice-local+playout 档）：
//! `GET /api/board/gateway` 读回配置非密钥面与链路观测；`POST /api/board/gateway`
//! 写 NVS 配置（host/port/mode/gw_token）。令牌字段只写不读，应答/日志零回显。

use super::*;

/// POST /api/board/gateway——网关配置写口（body 有界 512B → 鉴权 → 解析 → NVS）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_gw_write(req: *mut httpd_req_t, bus: &Arc<Mutex<Bus>>) -> i32 {
    let body = match rr3_body_or_400(
        req,
        "gateway",
        b"gateway body out of bounds\0",
        b"gateway body recv failed\0",
    ) {
        Ok(b) => b,
        Err(r) => return r,
    };
    if let Some(r) = rr3_auth_gate(req, "写口 gateway", Some(&body)) {
        return r;
    }
    let reply = crate::gateway::rr3_gw_parse_body(&body)
        .and_then(|p| crate::gateway::rr3_gw_cfg_set(&p))
        .map_or_else(
            |e| serde_json::json!({"ok": false, "err": e}).to_string(),
            |cfg| {
                crate::gateway::rr3_gw_start(bus);
                serde_json::json!({
                    "ok": true,
                    "host": cfg.host,
                    "port": cfg.port,
                    "mode": cfg.mode.as_str(),
                    "token_set": !cfg.token.is_empty(),
                })
                .to_string()
            },
        );
    resp_json(req, &reply)
}

/// GET /api/board/gateway——网关配置（token 零回显）+ 链路状态/收发计数。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_gw_get(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 gateway", None) {
        return r;
    }
    let cfg = crate::gateway::rr3_gw_cfg_get();
    resp_json(req, &crate::gateway::rr3_gw_get_json(&cfg))
}
