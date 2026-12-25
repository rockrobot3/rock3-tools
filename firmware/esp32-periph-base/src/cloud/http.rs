// SPDX-License-Identifier: Apache-2.0
//! 云 HTTP 传输面（W6-2 自 cloud.rs 抽出；W7-b2 增流式读）：`esp_http_client` +
//! mbedTLS 证书束，单轮串行。请求体装配与应答解析在 `rr-cloud-proto`，本件只做
//! 字节收发与状态码收敛；错误在源头按 `Rr3TransportError{kind,status,raw}` 结构化，
//! 重试判据按 kind 分类（文案只入日志）。
//!
//! 两条读路：整段 `rr3_http_read`（ASR/LLM 小 JSON）与流式 `rr3_http_post_stream`
//! （TTS 4 KB 边收边播）。流式一旦向 sink 投出数据就不再重试——重放音频比失败更糟；
//! 首块之前仍按契约最多 2 次、500 ms。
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
use rr_cloud_proto::{rr3_cloud_retryable, rr3_kind_of_status, Rr3ErrKind, Rr3TransportError};

/// 结构化错误构造（`status = 0` 的传输/解析类故障）。
pub(super) fn rr3_ferr(kind: Rr3ErrKind, raw: impl Into<String>) -> Rr3TransportError {
    Rr3TransportError::rr3_new(kind, 0, raw.into())
}

mod asr;
mod stream;

pub(crate) use asr::{rr3_post_asr, Rr3PcmSrc, Rr3SliceSrc, Rr3SpoolSrc};
pub(crate) use stream::{rr3_http_post_stream, Rr3StreamSink};

/// 单跳超时（8 s）：三跳同源。必须 **< dialog 心跳窗 10 s**——阻塞读期间无法
/// 续拍，单跳超过心跳窗会让监督壳把正在等云的 dialog 判死。
const HTTP_TIMEOUT_MS: i32 = 8_000;
/// ASR 弱网策略（S3 余量③，0015 §6-1）：单跳 8 s 不放宽（心跳安全边际），
/// 韧性靠**多一次尝试**：3 次 + 退避 500/1500 ms = 有界 26 s，每跳之间续拍。
const ASR_ATTEMPTS: usize = 3;
const ASR_RETRY_DELAY_MS: [u64; 2] = [500, 1_500];
const RETRY_DELAY_MS: u64 = 500;
/// ASR/LLM JSON 应答上限（64 KB；识别长文本与补全回复的合理上界）。
pub(crate) const MAX_JSON: usize = 65_536;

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

/// 初始化客户端并挂头（URL/auth/ctype 的 C 串由调用方保活到 cleanup；
/// `timeout_ms` 统一为 [`HTTP_TIMEOUT_MS`]，不按接口放宽）。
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

/// 打开连接 → 写请求体 → 取状态码（200 之外按结构化 HTTP 错误回传）。
fn rr3_send(
    client: esp_http_client_handle_t,
    body: &[u8],
    interface: &str,
) -> Result<(), Rr3TransportError> {
    rr3_open(client, body.len())?;
    rr3_write(client, body)?;
    rr3_head(client, interface)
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

/// 取响应头并校验 200。
fn rr3_head(client: esp_http_client_handle_t, interface: &str) -> Result<(), Rr3TransportError> {
    // SAFETY：client 有效；返回长度不参与判定（状态码另取）。
    unsafe { esp_http_client_fetch_headers(client) };
    // SAFETY：头已取回，状态码只读。
    let status = unsafe { esp_http_client_get_status_code(client) };
    if status == 200 {
        Ok(())
    } else {
        Err(Rr3TransportError::rr3_new(
            rr3_kind_of_status(status),
            status,
            format!("{interface} HTTP {status}"),
        ))
    }
}

/// 一次 HTTPS POST（原始字节响应）。
pub(crate) fn rr3_http_post(
    interface: &str,
    url: &str,
    key: &str,
    body: &[u8],
    content_type: &str,
    max_body: usize,
) -> Result<Vec<u8>, Rr3TransportError> {
    let (url_c, auth, ctype) = rr3_cstrs(url, key, content_type)?;
    let client = rr3_client(&url_c, auth.as_deref(), &ctype, HTTP_TIMEOUT_MS)?;
    crate::mem::rr3_heap_mark(interface, "http-open");
    let rc =
        rr3_send(client, body, interface).and_then(|()| rr3_http_read(client, interface, max_body));
    crate::mem::rr3_heap_mark(interface, "http-done");
    // SAFETY：client 由上面 init 且只在此处 cleanup。
    unsafe { esp_http_client_cleanup(client) };
    rc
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

/// 有界重试（契约 §4：最多 2 次尝试、500 ms；只对瞬时失败续打）。
pub(crate) fn rr3_post_retry(
    interface: &str,
    url: &str,
    key: &str,
    body: &[u8],
    content_type: &str,
    max_body: usize,
) -> Result<Vec<u8>, Rr3TransportError> {
    let mut last = rr3_ferr(Rr3ErrKind::Unknown, String::new());
    for attempt in 0..2 {
        // 单次 HTTP 上限 8 s < dialog 心跳窗 10 s；每次尝试前后各续一拍，
        // 长云调用（ASR/LLM/TTS）不会把 dialog 任务误判 dead。
        crate::cloud::rr3_cloud_beat();
        let rc = rr3_http_post(interface, url, key, body, content_type, max_body);
        crate::cloud::rr3_cloud_beat();
        match rc {
            Ok(v) => return Ok(v),
            Err(e) => {
                if !rr3_cloud_retryable(e.kind) {
                    return Err(e);
                }
                last = e;
            }
        }
        if attempt == 0 {
            thread::sleep(Duration::from_millis(RETRY_DELAY_MS));
        }
    }
    Err(last)
}
