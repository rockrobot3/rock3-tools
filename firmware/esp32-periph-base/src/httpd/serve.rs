// SPDX-License-Identifier: Apache-2.0
//! unsafe 壳层：WiFi STA 起栈、httpd_start 与白名单 endpoint 注册。

use esp_idf_sys::{esp_timer_get_time, httpd_req_get_hdr_value_str};

use super::*;

mod wifi;
use wifi::*;

mod start;
pub(crate) use start::rr3_httpd_spawn;

mod req;
#[cfg(feature = "cloud")]
use req::req_body_read_max;
use req::{req_body_read, req_method, req_uri, resp_429, resp_err, resp_json, BodyErr};

// ---------------------------------------------------------------------------
// HTTP 原语与 endpoint 处理臂；配置腿起栈面在 `start.rs`
// ---------------------------------------------------------------------------

/// httpd 任务栈（账面见模块文档；同 THREAD_STACK 口径）。
#[cfg(not(feature = "no-http"))]
pub(super) const HTTPD_STACK_SIZE: usize = 16384;
/// HTTP 监听口（板侧只读面，80 与 host 面板同档；端口号住常量＝资源参数
/// 同型病例的既有口径，本件不定新配置键）。
#[cfg(not(feature = "no-http"))]
pub(super) const HTTPD_SERVER_PORT: u16 = 80;

/// bus 单点（handler 裸壳取态的唯一入口——OnceLock 存 Arc clone，无裸指针
/// user_ctx；板侧单点先例 = [`crate::state::BOARD_BINDINGS`] 同形状）。
pub(super) static HTTPD_BUS: OnceLock<Arc<Mutex<Bus>>> = OnceLock::new();

/// GET /——板端配网页。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_index(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    httpd_resp_set_type(req, c"text/html; charset=utf-8".as_ptr());
    httpd_resp_send(
        req,
        RR3_BOARD_INDEX_HTML.as_ptr() as *const _,
        RR3_BOARD_INDEX_HTML.len() as _,
    )
}

/// 鉴权单点（N-30）：读口与写口共用——令牌来源按端点取（头 `X-RR3-Token` 或
/// JSON body `token`），恒时比较 + 5 次/60s 短锁；正确令牌不受锁定影响。
///
/// # Safety: req 为有效请求指针；仅读请求头并写 401/429 应答。
unsafe fn rr3_auth_gate(req: *mut httpd_req_t, name: &str, body: Option<&[u8]>) -> Option<i32> {
    let hdr = req_hdr_token(req);
    let body_tok = body.and_then(rr3_body_token);
    let token = hdr.as_deref().or(body_tok.as_deref());
    match rr3_auth_check(token, rr3_auth_now()) {
        Rr3AuthRes::Ok => None,
        Rr3AuthRes::Locked => {
            println!("[periph] {name} 拒收：令牌错误次数达阈值，锁定 {RR3_AUTH_WIN_SECS}s");
            Some(resp_429(req, "too many auth failures"))
        }
        Rr3AuthRes::Deny => {
            println!("[periph] {name} 拒收：admin token 缺失或错误");
            Some(resp_err(
                req,
                httpd_err_code_t_HTTPD_401_UNAUTHORIZED,
                b"admin token missing or invalid\0",
            ))
        }
    }
}

/// 单调秒（`esp_timer_get_time` µs → s；只作限速窗口时基）。
fn rr3_auth_now() -> u64 {
    // SAFETY: 无参只读 IDF 时钟，任意上下文可调用。
    unsafe { esp_timer_get_time() }.unsigned_abs() / 1_000_000
}

/// GET /api/board/state——出锁组 JSON（快照取窗内不组串，模块文档纪律）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_state(req: *mut httpd_req_t, bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 state", None) {
        return r;
    }
    resp_json(req, &rr3_state_json(&rr3_state_snapshot(bus)))
}

/// GET /api/board/health——自治监督壳快照（W3-2b）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_health(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 health", None) {
        return r;
    }
    resp_json(req, &crate::autonomy::rr3_health_json())
}

/// GET /api/board/bindings——注入绑定读数。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_bindings(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "读口 bindings", None) {
        return r;
    }
    let snap = rr3_bindings_snap();
    resp_json(req, &rr3_bindings_json(snap.as_ref()))
}

/// POST /api/board/wifi——事务性配网写口（批N14 件二）：body 有界收（fail-closed）
/// → 鉴权 → 解析 → 形制 → 事务；HTTP 层失败 400/401 拒收，业务层失败一律 200
/// JSON 如实应答。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_wifi_write(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    let body = match req_body_read(req) {
        Ok(b) => b,
        Err(BodyErr::Bounds) => {
            println!("[periph] 写口 wifi 拒收：body 空或超 {RR3_WIFI_BODY_MAX}B");
            return resp_err(
                req,
                httpd_err_code_t_HTTPD_400_BAD_REQUEST,
                b"wifi body out of bounds\0",
            );
        }
        Err(BodyErr::Recv) => {
            println!("[periph] 写口 wifi 拒收：body 收包不完整");
            return resp_err(
                req,
                httpd_err_code_t_HTTPD_400_BAD_REQUEST,
                b"wifi body recv failed\0",
            );
        }
    };
    if let Some(r) = rr3_auth_gate(req, "写口 wifi", Some(&body)) {
        return r;
    }
    // 阶段名保持契约词（"body"/"form"）：解析/形制错误各自映射，不把详细文案
    // 漏进 `stage` 字段（应答四字段是客户端判据）。
    let result = rr3_wifi_write_body(&body)
        .map_err(|_| "body")
        .and_then(|(s, p)| {
            crate::cred::rr3_cred_form_check(&s, &p)
                .map(|()| (s, p))
                .map_err(|_| "form")
        })
        .map_or_else(Rr3WifiWriteResult::rejected, |(s, p)| {
            rr3_wifi_write_apply(&s, &p)
        });
    resp_json(req, &rr3_wifi_write_json(&result))
}

/// 播放 body 上界（W4-2）：128 KB ≈ 4 s @16k mono s16；超限 fail-closed 400。
#[cfg(feature = "cloud")]
const RR3_PLAY_BODY_MAX: usize = 131_072;

/// POST /api/board/play——raw PCM/WAV body（W4-2）：令牌走 `X-RR3-Token` 头，
/// 入队即应答（播放异步；完成/失败行见串口 `[spk]`）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
#[cfg(feature = "cloud")]
pub(crate) unsafe fn handle_play(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "写口 play", None) {
        return r;
    }
    let Ok(body) = req_body_read_max(req, RR3_PLAY_BODY_MAX) else {
        println!("[periph] 写口 play 拒收：body 空/超 {RR3_PLAY_BODY_MAX}B 或收包不完整");
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"play body out of bounds or recv failed\0",
        );
    };
    let n = body.len();
    let reply = match crate::cloud::rr3_play_async(body) {
        Ok(()) => format!("{{\"ok\":true,\"bytes\":{n}}}"),
        Err(e) => format!("{{\"ok\":false,\"err\":\"{e}\"}}"),
    };
    resp_json(req, &reply)
}

/// 云配置/朗读写口 body 上界（1024 B：512 B 文本 + JSON 键壳 + key 值）。
#[cfg(feature = "cloud")]
const RR3_CLOUD_BODY_MAX: usize = 1024;

/// POST /api/board/cloud——云 TTS 配置写口（rock3-base/model/voice + 可选 key → NVS）。
/// key 只进 NVS，应答与日志均不回显值。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
#[cfg(feature = "cloud")]
pub(crate) unsafe fn handle_cloud(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read_max(req, RR3_CLOUD_BODY_MAX) else {
        println!("[periph] 写口 cloud 拒收：body 空/超 {RR3_CLOUD_BODY_MAX}B 或收包不完整");
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"cloud body out of bounds or recv failed\0",
        );
    };
    if let Some(r) = rr3_auth_gate(req, "写口 cloud", Some(&body)) {
        return r;
    }
    let reply = crate::cloud::rr3_cloud_write(&body).map_or_else(
        |e| format!("{{\"ok\":false,\"err\":\"{e}\"}}"),
        |()| "{\"ok\":true}".to_string(),
    );
    resp_json(req, &reply)
}

/// POST /api/board/say——朗读写口（JSON `{token,text}` → 云 TTS → 播放队列）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
#[cfg(feature = "cloud")]
pub(crate) unsafe fn handle_say(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read_max(req, RR3_CLOUD_BODY_MAX) else {
        println!("[periph] 写口 say 拒收：body 空/超 {RR3_CLOUD_BODY_MAX}B 或收包不完整");
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"say body out of bounds or recv failed\0",
        );
    };
    if let Some(r) = rr3_auth_gate(req, "写口 say", Some(&body)) {
        return r;
    }
    let reply = crate::cloud::rr3_say_body(&body).map_or_else(
        |e| format!("{{\"ok\":false,\"err\":\"{e}\"}}"),
        |text| match crate::cloud::rr3_say(text) {
            Ok(()) => "{\"ok\":true}".to_string(),
            Err(e) => format!("{{\"ok\":false,\"err\":\"{e}\"}}"),
        },
    );
    resp_json(req, &reply)
}

/// 对话 body 上界（W6）：128 KB ≈ 4 s @16k mono s16（手动验收入口；麦克风路径
/// 走 PSRAM 缓冲，不占 HTTP body）。
#[cfg(feature = "cloud")]
const RR3_DIALOG_BODY_MAX: usize = 131_072;

/// POST /api/board/stop——显式停播（R1-d，宿主/面板 stop 不受 L0 VAD 门控限制）：
/// 置本地取消标志并立即中止播放环，播放等待 50ms 内收敛 `tts_fail`。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
#[cfg(feature = "cloud")]
pub(crate) unsafe fn handle_stop(req: *mut httpd_req_t, bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "写口 stop", None) {
        return r;
    }
    crate::dialog::rr3_dialog_stop(bus);
    resp_json(req, "{\"ok\":true}")
}

/// POST /api/board/dialog——手动触发一整轮（W6）：raw 16 kHz mono WAV/PCM，
/// 令牌走 `X-RR3-Token` 头；入队即应答（识别/补全/播放异步，进度见串口 `[dialog]`）。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
#[cfg(feature = "cloud")]
pub(crate) unsafe fn handle_dialog(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    if let Some(r) = rr3_auth_gate(req, "写口 dialog", None) {
        return r;
    }
    let Ok(body) = req_body_read_max(req, RR3_DIALOG_BODY_MAX) else {
        println!("[periph] 写口 dialog 拒收：body 空/超 {RR3_DIALOG_BODY_MAX}B 或收包不完整");
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"dialog body out of bounds or recv failed\0",
        );
    };
    let reply = match crate::dialog::rr3_dialog_body(&body)
        .and_then(|pcm| crate::cloud::rr3_turn(pcm).map_err(|e| e.to_string()))
    {
        Ok(()) => serde_json::json!({"ok": true}).to_string(),
        Err(e) => serde_json::json!({"ok": false, "err": e}).to_string(),
    };
    resp_json(req, &reply)
}

/// POST /api/board/oled——OLED 提示文本（DoA 3×10 现场提示；ASCII ≤63 B）。
/// 写 `st.last_text` 并切回文本模式，运行面下一次 `RedrawOled` 上屏。
///
/// # Safety: req 为 esp_http_server 传入的非空有效指针，仅本次回调内使用。
pub(crate) unsafe fn handle_oled(req: *mut httpd_req_t, bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read(req) else {
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_400_BAD_REQUEST,
            b"oled body out of bounds\0",
        );
    };
    if let Some(r) = rr3_auth_gate(req, "写口 oled", Some(&body)) {
        return r;
    }
    let reply = match rr3_oled_body(&body) {
        Ok(w) => {
            {
                let mut b = lock_bus(bus);
                b.st.last_text = w.text;
                b.st.expr_mode = false;
                b.st.frame_mode = false;
                b.st.oled_hold = w.hold;
            }
            push_job(bus, Job::RedrawOled);
            "{\"ok\":true}".to_string()
        }
        Err(e) => serde_json::json!({"ok": false, "err": e}).to_string(),
    };
    resp_json(req, &reply)
}

/// `X-RR3-Token` 头读取（上限 128 B；缺失/非 UTF-8 → None）。
///
/// # Safety: req 为有效请求指针；`httpd_req_get_hdr_value_str` 只读请求头。
unsafe fn req_hdr_token(req: *mut httpd_req_t) -> Option<String> {
    let mut buf = [0u8; 128];
    if httpd_req_get_hdr_value_str(
        req,
        c"X-RR3-Token".as_ptr(),
        buf.as_mut_ptr() as *mut _,
        buf.len(),
    ) != ESP_OK
    {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end]).ok().map(str::to_string)
}

/// POST /api/board/reboot——动作面：应答先行落链再重启（`esp_restart` 不返回；
/// 重启即断链，故先 send 后 restart）。鉴权失败一律 401/429。
///
/// # Safety: req 为有效请求指针；esp_restart 不返回，调用后不再依赖本次请求。
pub(crate) unsafe fn handle_reboot(req: *mut httpd_req_t, _bus: &Arc<Mutex<Bus>>) -> i32 {
    let Ok(body) = req_body_read(req) else {
        println!("[periph] 写口 reboot 拒收：admin token 缺失或错误");
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_401_UNAUTHORIZED,
            b"admin token missing or invalid\0",
        );
    };
    if let Some(r) = rr3_auth_gate(req, "写口 reboot", Some(&body)) {
        return r;
    }
    let _ = resp_json(req, "{\"ok\":true}");
    println!("[periph] 写口 reboot 应答已发——esp_restart");
    esp_restart()
}

/// 白名单统一 handler：req→路由纯函数→分派到各端点处理臂。表外 404 fail-closed。
///
/// # Safety: IDF 回调契约——req 有效且仅回调期间；不保存、不跨线程传递。
pub(super) unsafe extern "C" fn rr3_httpd_dispatch(req: *mut httpd_req_t) -> i32 {
    let Some(bus) = HTTPD_BUS.get() else {
        // 未装配即被请求到（时序防御）：OnceLock 在 httpd_start 前写入，常态不可达
        return resp_err(
            req,
            httpd_err_code_t_HTTPD_404_NOT_FOUND,
            b"board bus unavailable\0",
        );
    };
    let method = req_method(req);
    let path = req_uri(req);
    rr3_route_lookup(method, &path).map_or_else(
        || {
            println!("[periph] HTTP 白名单外拒收 method={method} path={path}");
            resp_err(
                req,
                httpd_err_code_t_HTTPD_404_NOT_FOUND,
                b"not in board route whitelist\0",
            )
        },
        |handler| handler(req, bus),
    )
}
