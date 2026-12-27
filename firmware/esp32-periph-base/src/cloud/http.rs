// SPDX-License-Identifier: Apache-2.0
//! 云 HTTP 传输面（W6-2 自 cloud.rs 抽出；W7-b2 增流式读）：`esp_http_client` +
//! mbedTLS 证书束，单轮串行。请求体装配与应答解析在 `rr-cloud-proto`，本件只做
//! 字节收发与状态码原样回传；重试/退避/取消/错误分类全部由共享
//! `rr3_cloud_call` 策略裁决（host/ESP 同源），文案只入日志。
//!
//! 两条读路：整段 `rr3_http_read`（ASR/LLM 小 JSON）与流式 `rr3_http_post_stream`
//! （TTS 4 KB 边收边播）。流式一旦向 sink 投出数据就不再重试——重放音频比失败更糟；
//! 首块之前由共享策略按契约常量重试。
//!
//! 只被 `cloud`（TTS）与 `dialog`（ASR/LLM）调用；key 空＝不带 Authorization 头
//! （local 免鉴权），key 值不出日志。ASR 分段写与 PCM 源在 [`asr`] 子模块。

use std::ffi::{CStr, CString};
use std::thread;
use std::time::Duration;

use esp_idf_sys::esp_http_client_method_t_HTTP_METHOD_POST;
use esp_idf_sys::{
    esp_crt_bundle_attach, esp_http_client_cleanup, esp_http_client_config_t,
    esp_http_client_fetch_headers, esp_http_client_get_status_code, esp_http_client_handle_t,
    esp_http_client_init, esp_http_client_open, esp_http_client_read, esp_http_client_set_header,
    esp_http_client_write, ESP_OK,
};
use rr_cloud_proto::{
    rr3_cloud_call, rr3_cloud_fail, rr3_policy_host, Rr3CloudReq, Rr3CloudResp, Rr3ErrKind,
    Rr3NeverCancel, Rr3Sleeper, Rr3Transport, Rr3TransportErr, Rr3TransportError,
};

/// 结构化错误构造（`status = 0` 的传输/解析类故障）。
pub(super) fn rr3_ferr(kind: Rr3ErrKind, raw: impl Into<String>) -> Rr3TransportError {
    Rr3TransportError::rr3_new(kind, 0, raw.into())
}

mod asr;
mod stream;

pub(crate) use asr::{rr3_post_asr, Rr3PcmSrc, Rr3SliceSrc, Rr3SpoolSrc};
pub(crate) use stream::{rr3_http_post_stream, Rr3StreamSink};

/// ASR/LLM JSON 应答上限（64 KB；识别长文本与补全回复的合理上界）。
pub(crate) const MAX_JSON: usize = 65_536;

/// 结构化错误 → 共享策略传输事实（Fatal 保留不可重试协议错）。
fn rr3_map_ferr(e: Rr3TransportError) -> Rr3TransportErr {
    match e.kind {
        Rr3ErrKind::Cancelled => Rr3TransportErr::Cancelled,
        Rr3ErrKind::Timeout => Rr3TransportErr::Timeout,
        Rr3ErrKind::Connect
        | Rr3ErrKind::Network
        | Rr3ErrKind::RateLimited
        | Rr3ErrKind::Server
        | Rr3ErrKind::HttpOther => Rr3TransportErr::Network(e.raw),
        _ => Rr3TransportErr::Fatal(e.raw),
    }
}

/// 共享策略休眠适配：续 dialog 心跳 + 点名重试等待。
struct Rr3Sleep<'a> {
    interface: &'a str,
}

impl Rr3Sleeper for Rr3Sleep<'_> {
    fn rr3_sleep(&mut self, ms: u32) {
        crate::cloud::rr3_cloud_beat();
        println!("[cloud] {} 重试退避 {}ms", self.interface, ms);
        thread::sleep(Duration::from_millis(u64::from(ms)));
        crate::cloud::rr3_cloud_beat();
    }
}

/// 三个 C 串（url/auth/content-type）；NUL 显式拒。
fn rr3_cstrs(
    url: &str,
    key: &str,
    content_type: &str,
) -> Result<(CString, Option<CString>, CString), Rr3TransportError> {
    let Ok(url_c) = CString::new(url) else {
        return Err(rr3_ferr(Rr3ErrKind::Client, "url 含 NUL"));
    };
    let Ok(ctype) = CString::new(content_type) else {
        return Err(rr3_ferr(Rr3ErrKind::Client, "content-type 含 NUL"));
    };
    let auth = if key.is_empty() {
        None
    } else {
        let Ok(a) = CString::new(format!("Bearer {key}")) else {
            return Err(rr3_ferr(Rr3ErrKind::Client, "key 含 NUL"));
        };
        Some(a)
    };
    Ok((url_c, auth, ctype))
}

/// 初始化客户端并挂头（URL/auth/ctype 的 C 串由调用方保活到 cleanup）。
fn rr3_client(
    url_c: &CStr,
    auth: Option<&CStr>,
    ctype: &CStr,
    timeout_ms: i32,
) -> Result<esp_http_client_handle_t, Rr3TransportError> {
    let cfg = esp_http_client_config_t {
        url: url_c.as_ptr(),
        method: esp_http_client_method_t_HTTP_METHOD_POST,
        timeout_ms,
        crt_bundle_attach: Some(esp_crt_bundle_attach),
        ..Default::default()
    };
    // SAFETY：cfg/url_c/ctype 活到 cleanup；handle 配对 init/cleanup。
    let client = unsafe { esp_http_client_init(&cfg) };
    let Some(client) = (!client.is_null()).then_some(client) else {
        return Err(rr3_ferr(
            Rr3ErrKind::Network,
            "云端不可达: HTTP 客户端初始化失败（堆不足？）",
        ));
    };
    // SAFETY：client 有效；头名/值为 C 串且活到调用结束。
    let h1 =
        unsafe { esp_http_client_set_header(client, c"Content-Type".as_ptr(), ctype.as_ptr()) };
    let h2 = auth.map_or(ESP_OK, |a| unsafe {
        esp_http_client_set_header(client, c"Authorization".as_ptr(), a.as_ptr())
    });
    if h1 == ESP_OK && h2 == ESP_OK {
        Ok(client)
    } else {
        // SAFETY：client 刚 init，失败路径成对 cleanup。
        unsafe { esp_http_client_cleanup(client) };
        Err(rr3_ferr(Rr3ErrKind::Network, "云端不可达: 请求头设置失败"))
    }
}

/// 打开请求体通道（`content_len` 必须与实际写入字节数一致）。
fn rr3_open(client: esp_http_client_handle_t, content_len: usize) -> Result<(), Rr3TransportError> {
    // SAFETY：client 有效；写长由调用方给定。
    let opened = unsafe { esp_http_client_open(client, content_len as i32) };
    if opened == ESP_OK {
        Ok(())
    } else {
        Err(rr3_ferr(
            Rr3ErrKind::Connect,
            format!("云端不可达: open err={opened}"),
        ))
    }
}

/// 写一段请求体（短写循环；n<=0 视为传输失败）。
fn rr3_write(client: esp_http_client_handle_t, bytes: &[u8]) -> Result<(), Rr3TransportError> {
    let mut off = 0usize;
    while off < bytes.len() {
        // SAFETY：client 已 open；切片剩余长度由 off 保证不超过 bytes。
        let n = unsafe {
            esp_http_client_write(
                client,
                bytes[off..].as_ptr() as *const _,
                (bytes.len() - off) as i32,
            )
        };
        if n <= 0 {
            return Err(rr3_ferr(Rr3ErrKind::Network, "云端不可达: 请求体写失败"));
        }
        off += n as usize;
    }
    Ok(())
}

/// 取响应头并回传状态码（分类归共享策略，不在此处拒非 2xx）。
fn rr3_status(client: esp_http_client_handle_t) -> i32 {
    // SAFETY：client 有效；返回长度不参与判定（状态码另取）。
    unsafe { esp_http_client_fetch_headers(client) };
    // SAFETY：头已取回，状态码只读。
    unsafe { esp_http_client_get_status_code(client) }
}

/// 一次 HTTPS POST：原始状态码与响应字节（非 2xx 不读体，交策略分类）。
fn rr3_http_exchange(
    url: &str,
    key: &str,
    body: &[u8],
    content_type: &str,
    max_body: usize,
    timeout_ms: u32,
    interface: &str,
) -> Result<Rr3CloudResp, Rr3TransportError> {
    let (url_c, auth, ctype) = rr3_cstrs(url, key, content_type)?;
    let client = rr3_client(&url_c, auth.as_deref(), &ctype, timeout_ms as i32)?;
    crate::mem::rr3_heap_mark(interface, "http-open");
    let rc = rr3_http_do(client, body, interface, max_body);
    crate::mem::rr3_heap_mark(interface, "http-done");
    // SAFETY：client 由上面 init 且只在此处 cleanup。
    unsafe { esp_http_client_cleanup(client) };
    rc
}

/// 写请求体 → 取状态码 → 2xx 读体；非 2xx 原样回状态。
fn rr3_http_do(
    client: esp_http_client_handle_t,
    body: &[u8],
    interface: &str,
    max_body: usize,
) -> Result<Rr3CloudResp, Rr3TransportError> {
    rr3_open(client, body.len())?;
    rr3_write(client, body)?;
    let status = rr3_status(client);
    if !(200..300).contains(&status) {
        return Ok(Rr3CloudResp {
            status,
            body: Vec::new(),
        });
    }
    let body = rr3_http_read(client, interface, max_body)?;
    Ok(Rr3CloudResp { status, body })
}

/// 读一块应答（含心跳续拍）：`Ok(None)` = EOF，`Ok(Some(n))` = 本块字节数。
fn rr3_read_chunk(
    client: esp_http_client_handle_t,
    buf: &mut [u8],
) -> Result<Option<usize>, Rr3TransportError> {
    // 分块读可能跨过 dialog 心跳窗（服务端慢/弱网/流式生成）：逐块续一拍。
    crate::cloud::rr3_cloud_beat();
    // SAFETY：client 有效；缓冲可写；长度按缓冲大小给。
    let n = unsafe { esp_http_client_read(client, buf.as_mut_ptr() as *mut _, buf.len() as i32) };
    if n < 0 {
        return Err(rr3_ferr(Rr3ErrKind::Timeout, "云端不可达: 读响应失败"));
    }
    Ok((n > 0).then_some(n as usize))
}

/// 读响应体（≤ `max_body`；n<0 传输错、n==0 EOF）。
fn rr3_http_read(
    client: esp_http_client_handle_t,
    interface: &str,
    max_body: usize,
) -> Result<Vec<u8>, Rr3TransportError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut first = true;
    while let Some(n) = rr3_read_chunk(client, &mut buf)? {
        if out.len() + n > max_body {
            return Err(rr3_ferr(
                Rr3ErrKind::Unknown,
                format!("{interface} 应答超上限"),
            ));
        }
        out.extend_from_slice(&buf[..n]);
        if first {
            crate::mem::rr3_heap_mark(interface, "rx-first");
            first = false;
        }
    }
    if out.is_empty() {
        return Err(rr3_ferr(
            Rr3ErrKind::Unknown,
            format!("{interface} 应答为空"),
        ));
    }
    crate::mem::rr3_heap_mark(interface, "rx-done");
    Ok(out)
}

/// 整段 POST 传输适配：一次尝试只做收发，重试/分类归 `rr3_cloud_call`。
struct Rr3HttpT<'a> {
    url: &'a str,
    key: &'a str,
    ctype: &'a str,
    max_body: usize,
    attempts: u8,
}

impl Rr3Transport for Rr3HttpT<'_> {
    fn rr3_send(&mut self, req: &Rr3CloudReq) -> Result<Rr3CloudResp, Rr3TransportErr> {
        self.attempts = req.attempt;
        crate::cloud::rr3_cloud_beat();
        let rc = rr3_http_exchange(
            self.url,
            self.key,
            &req.body,
            self.ctype,
            self.max_body,
            rr_cloud_proto::rr3_retry_timeout_ms(u64::from(req.timeout_ms), req.attempt) as u32,
            &req.interface,
        );
        crate::cloud::rr3_cloud_beat();
        rc.map_err(rr3_map_ferr)
    }
}

/// 统一云 POST（LLM 小 JSON）：共享策略循环 + 终态错误面；只回 2xx 应答体。
pub(crate) fn rr3_post_retry(
    interface: &str,
    url: &str,
    key: &str,
    body: &[u8],
    content_type: &str,
    max_body: usize,
) -> Result<Vec<u8>, Rr3TransportError> {
    let _lease = crate::cloud::rr3_cloud_lease();
    let mut transport = Rr3HttpT {
        url,
        key,
        ctype: content_type,
        max_body,
        attempts: 0,
    };
    let mut sleeper = Rr3Sleep { interface };
    match rr3_cloud_call(
        &mut transport,
        &rr3_policy_host(),
        interface,
        body,
        &Rr3NeverCancel,
        &mut sleeper,
    ) {
        Ok(resp) => Ok(resp.body),
        Err(e) => Err(rr3_cloud_fail(interface, "LLM", &e, transport.attempts)),
    }
}
