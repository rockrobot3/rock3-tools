// SPDX-License-Identifier: Apache-2.0
//! 流式下载（W7-b2 自 `http.rs` 拆出）：TTS 4 KB 边收边播。
//!
//! 重试纪律：sink 尚未开始播（`rr3_started=false`）时由共享 `rr3_cloud_call`
//! 按契约重试；一旦开始播，任何失败立即返回并 `rr3_abort`，绝不重放已播音频。
//! 错误在源头按 `Rr3TransportError{kind,status,raw}` 结构化，重试判据按 kind 分类。

use esp_idf_sys::{
    esp_http_client_cleanup, esp_http_client_get_content_length, esp_http_client_handle_t,
};
use rr_cloud_proto::{
    rr3_cloud_call, rr3_cloud_fail, rr3_policy_host, Rr3CloudReq, Rr3CloudResp, Rr3ErrKind,
    Rr3NeverCancel, Rr3Transport, Rr3TransportErr, Rr3TransportError,
};

use super::{
    rr3_client, rr3_cstrs, rr3_ferr, rr3_map_ferr, rr3_open, rr3_read_chunk, rr3_status, rr3_write,
    Rr3Sleep,
};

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

/// 流式传输适配：一次尝试只做收发；sink 已起播的错误折不可重试并保留原始错误。
struct Rr3StreamT<'a> {
    url: &'a str,
    key: &'a str,
    ctype: &'a str,
    max_body: usize,
    sink: &'a mut dyn Rr3StreamSink,
    got: usize,
    attempts: u8,
    fatal: Option<Rr3TransportError>,
}

impl Rr3Transport for Rr3StreamT<'_> {
    fn rr3_send(&mut self, req: &Rr3CloudReq) -> Result<Rr3CloudResp, Rr3TransportErr> {
        self.attempts = req.attempt;
        self.sink.rr3_reset();
        crate::cloud::rr3_cloud_beat();
        let rc = rr3_stream_once(
            self.url,
            self.key,
            self.ctype,
            &req.body,
            self.max_body,
            &mut *self.sink,
            rr_cloud_proto::rr3_retry_timeout_ms(u64::from(req.timeout_ms), req.attempt) as u32,
            &req.interface,
        );
        crate::cloud::rr3_cloud_beat();
        match rc {
            Ok((status, got)) => {
                self.got = got;
                Ok(Rr3CloudResp {
                    status,
                    body: Vec::new(),
                })
            }
            Err(e) => {
                if self.sink.rr3_started() {
                    self.fatal = Some(e);
                    Err(Rr3TransportErr::Cancelled)
                } else {
                    Err(rr3_map_ferr(e))
                }
            }
        }
    }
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
    let _lease = crate::cloud::rr3_cloud_lease();
    let mut transport = Rr3StreamT {
        url,
        key,
        ctype: content_type,
        max_body,
        sink,
        got: 0,
        attempts: 0,
        fatal: None,
    };
    let mut sleeper = Rr3Sleep { interface };
    let result = rr3_cloud_call(
        &mut transport,
        &rr3_policy_host(),
        interface,
        body,
        &Rr3NeverCancel,
        &mut sleeper,
    );
    match result {
        Ok(_) => Ok(transport.got),
        Err(e) => {
            if transport.sink.rr3_started() {
                transport.sink.rr3_abort();
                let fallback = rr3_cloud_fail(interface, "TTS", &e, transport.attempts);
                return Err(transport.fatal.take().unwrap_or(fallback));
            }
            Err(rr3_cloud_fail(interface, "TTS", &e, transport.attempts))
        }
    }
}

/// 单次流式尝试：init → send → 读块 → sink；cleanup 成对。
fn rr3_stream_once(
    url: &str,
    key: &str,
    content_type: &str,
    body: &[u8],
    max_body: usize,
    sink: &mut dyn Rr3StreamSink,
    timeout_ms: u32,
    interface: &str,
) -> Result<(i32, usize), Rr3TransportError> {
    let (url_c, auth, ctype) = rr3_cstrs(url, key, content_type)?;
    let client = rr3_client(&url_c, auth.as_deref(), &ctype, timeout_ms as i32)?;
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
) -> Result<(i32, usize), Rr3TransportError> {
    rr3_open(client, body.len())?;
    rr3_write(client, body)?;
    let status = rr3_status(client);
    if !(200..300).contains(&status) {
        return Ok((status, 0));
    }
    // SAFETY：头已取回，内容长度只读；-1 = chunked/未知。
    let len = unsafe { esp_http_client_get_content_length(client) };
    let total = (len > 0).then_some(len as usize);
    sink.rr3_begin(total);
    let got = rr3_read_chunks(client, interface, max_body, sink)?;
    rr3_stream_check(interface, got, total)?;
    crate::mem::rr3_heap_mark(interface, "rx-done");
    Ok((status, got))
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
