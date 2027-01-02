// SPDX-License-Identifier: Apache-2.0
//! 面板控制写口（按职责自 `serve.rs` 拆出）：表情触发、云台舵机、云配置读回。
//! 本册只做请求解析后的状态/作业排队与应答，慢 I2C/舵机动作仍在运行面。

use super::*;
use crate::log::rr3_info;

/// POST /api/board/face——表情面板触发（白名单 + hold_ms 到点回落 idle）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_face(req: *mut httpd_req_t, bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read(req) else {
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"face body out of bounds\0",
        );
    };
    if let Some(r) = rr3_auth_gate(req, "写口 face", Some(&body)) {
        return r;
    }
    let reply = match rr3_face_body(&body) {
        Ok(w) => {
            lock_bus(bus).st.oled_hold = false;
            crate::state::rr3_expr_temp(bus, &w.expression, w.hold_ms);
            serde_json::json!({"ok": true, "expression": w.expression, "hold_ms": w.hold_ms})
                .to_string()
        }
        Err(e) => serde_json::json!({"ok": false, "err": e}).to_string(),
    };
    resp_json(req, &reply)
}

/// POST /api/board/servo——舵机面板控制（pan/tilt 至少一个；过轴行程门；串行降级由
/// 运行面 `Job::Move` 执行，应答只表示已受理，实际角度以 state 回读为准）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_servo(req: *mut httpd_req_t, bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read(req) else {
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"servo body out of bounds\0",
        );
    };
    if let Some(r) = rr3_auth_gate(req, "写口 servo", Some(&body)) {
        return r;
    }
    let reply = match rr3_servo_body(&body) {
        Ok(w) => {
            lock_bus(bus).st.wander_on = false;
            push_job(
                bus,
                Job::Move {
                    pan: w.pan_raw,
                    tilt: w.tilt_raw,
                },
            );
            push_job(bus, Job::RedrawOled);
            rr3_info(
                "http",
                &format!(
                    "面板舵机逻辑目标 pan={:?} tilt={:?}（物理 raw {:?}/{:?} 已入队）",
                    w.pan, w.tilt, w.pan_raw, w.tilt_raw
                ),
            );
            serde_json::json!({
                "ok": true,
                "pan": w.pan,
                "tilt": w.tilt,
                "accepted": true,
            })
            .to_string()
        }
        Err(e) => serde_json::json!({"ok": false, "err": e}).to_string(),
    };
    resp_json(req, &reply)
}

/// GET /api/board/wifi——配网记录只读面（当前 SSID + 最近 SSID 历史，密码永不出板）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_wifi_history(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 wifi", None) {
        return r;
    }
    let current = crate::cred::rr3_cred_read().map(|c| c.ssid);
    let mut history = crate::cred::rr3_cred_history();
    if let Some(c) = &current {
        if !history.iter().any(|s| s == c) {
            history.insert(0, c.clone());
        }
    }
    let mut v = serde_json::json!({"ok": true, "current": current, "history": history});
    if let Some(obj) = v.as_object_mut() {
        if let Some(extra) = super::wifi::wifi_status_fields().as_object() {
            obj.extend(extra.clone());
        }
    }
    resp_json(req, &v.to_string())
}

/// GET /api/board/cloud——云配置读回（非密钥字段 + key_set 布尔，key 零回显）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
#[cfg(feature = "cloud")]
pub(crate) unsafe fn handle_cloud_get(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 cloud", None) {
        return r;
    }
    resp_json(req, &crate::cloud::rr3_cloud_json())
}
