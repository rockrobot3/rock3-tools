// SPDX-License-Identifier: Apache-2.0
//! 流式下载（W7-b2 自 `http.rs` 拆出）：TTS 4 KB 边收边播。
//!
//! 重试纪律：sink 尚未开始播（`rr3_started=false`）时按契约重试；一旦开始播，
//! 任何失败立即返回并 `rr3_abort`，绝不重放已播音频。错误在源头按
//! `Rr3TransportError{kind,status,raw}` 结构化，重试判据按 kind 分类。

use std::ffi::CStr;
use std::thread;
use std::time::Duration;

use esp_idf_sys::{
    esp_http_client_cleanup, esp_http_client_get_content_length, esp_http_client_handle_t,
};
use rr_cloud_proto::{
    rr3_cloud_retryable, Rr3ErrKind, Rr3TransportError, RR3_CONTRACT_HOST_ATTEMPTS,
    RR3_CONTRACT_HTTP_TIMEOUT_MS, RR3_CONTRACT_RETRY_DELAY_MS,
};

use super::{rr3_client, rr3_cstrs, rr3_ferr, rr3_read_chunk, rr3_send};

/// 流式读块（TTS 4 KB 搬运窗；栈上）。
const STREAM_BUF: usize = 4_096;

/// 流式应答接收端（TTS 边收边播的机制缝）：重试前 `reset`，头到齐 `begin`，
/// 每块 `chunk`；一旦 `started`（已有播放副作用），上层不得重试。
pub(crate) trait Rr3StreamSink {
    fn rr3_reset(&mut self);
    fn rr3_begin(&mut self, content_len: Option<usize>);
    fn rr3_chunk(&mut self, data: &[u8]) -> Result<(), String>;
    fn rr3_started(&self) -> bool;
    /// 中止已开始的播放（失败路径必调；未开始则无操作）。
    fn rr3_abort(&mut self) {}
}

/// 流式 POST：响应体按 4 KB 读块交给 sink；返回总字节数。
pub(crate) fn rr3_http_post_stream(
    interface: &str,
    url: &str,
    key: &str,
    body: &[u8],
    content_type: &str,
    sink: &mut dyn Rr3StreamSink,
    max_body: usize,
) -> Result<usize, Rr3TransportError> {
    let (url_c, auth, ctype) = rr3_cstrs(url, key, content_type)?;
    let mut last = rr3_ferr(Rr3ErrKind::Unknown, String::new());
    for attempt in 0..RR3_CONTRACT_HOST_ATTEMPTS {
        sink.rr3_reset();
        crate::cloud::rr3_cloud_beat();
        let rc = rr3_stream_try(
            &url_c,
            auth.as_deref(),
            &ctype,
            body,
            interface,
            max_body,
            sink,
        );
        crate::cloud::rr3_cloud_beat();
        match rc {
            Ok(n) => return Ok(n),
            Err(e) => {
                if sink.rr3_started() {
                    sink.rr3_abort();
                    return Err(e);
                }
                if !rr3_cloud_retryable(e.kind) {
                    return Err(e);
                }
                last = e;
            }
        }
        if attempt == 0 {
            thread::sleep(Duration::from_millis(RR3_CONTRACT_RETRY_DELAY_MS));
        }
    }
    Err(last)
}

/// 单次流式尝试：init → send → 读块 → sink；cleanup 成对。
fn rr3_stream_try(
    url_c: &CStr,
    auth: Option<&CStr>,
    ctype: &CStr,
    body: &[u8],
    interface: &str,
    max_body: usize,
    sink: &mut dyn Rr3StreamSink,
) -> Result<usize, Rr3TransportError> {
    let client = rr3_client(url_c, auth, ctype, RR3_CONTRACT_HTTP_TIMEOUT_MS as i32)?;
    crate::mem::rr3_heap_mark(interface, "http-open");
    let rc = rr3_stream_read(client, body, interface, max_body, sink);
    crate::mem::rr3_heap_mark(interface, "http-done");
    // SAFETY：client 由刚 init 且只在此处 cleanup。
    unsafe { esp_http_client_cleanup(client) };
    rc
}

/// 状态码后逐块读：长度已知则对账完整性，未知（chunked）只按上限收敛。
fn rr3_stream_read(
    client: esp_http_client_handle_t,
    body: &[u8],
    interface: &str,
    max_body: usize,
    sink: &mut dyn Rr3StreamSink,
) -> Result<usize, Rr3TransportError> {
    rr3_send(client, body, interface)?;
    // SAFETY：头已取回，内容长度只读；-1 = chunked/未知。
    let len = unsafe { esp_http_client_get_content_length(client) };
    let total = (len > 0).then_some(len as usize);
    sink.rr3_begin(total);
    let got = rr3_read_chunks(client, interface, max_body, sink)?;
    rr3_stream_check(interface, got, total)?;
    crate::mem::rr3_heap_mark(interface, "rx-done");
    Ok(got)
}

/// 逐块读（4 KB）并交 sink；返回总字节数。
fn rr3_read_chunks(
    client: esp_http_client_handle_t,
    interface: &str,
    max_body: usize,
    sink: &mut dyn Rr3StreamSink,
) -> Result<usize, Rr3TransportError> {
    let mut buf = [0u8; STREAM_BUF];
    let mut got = 0usize;
    let mut first = true;
    while let Some(n) = rr3_read_chunk(client, &mut buf)? {
        got += n;
        if got > max_body {
            return Err(rr3_ferr(
                Rr3ErrKind::Unknown,
                format!("{interface} 应答超上限"),
            ));
        }
        sink.rr3_chunk(&buf[..n]).map_err(|e| {
            rr3_ferr(
                Rr3ErrKind::Unknown,
                format!("{interface} 播放链路失败: {e}"),
            )
        })?;
        if first {
            crate::mem::rr3_heap_mark(interface, "rx-first");
            first = false;
        }
    }
    Ok(got)
}

/// 收尾判据：空回包显式拒；长度已知时必须逐字节收满。
fn rr3_stream_check(
    interface: &str,
    got: usize,
    total: Option<usize>,
) -> Result<(), Rr3TransportError> {
    if got == 0 {
        return Err(rr3_ferr(
            Rr3ErrKind::Unknown,
            format!("{interface} 应答为空"),
        ));
    }
    if let Some(total) = total {
        if got != total {
            return Err(rr3_ferr(
                Rr3ErrKind::Unknown,
                format!("{interface} 回包不完整 {got}/{total}B"),
            ));
        }
    }
    Ok(())
}
