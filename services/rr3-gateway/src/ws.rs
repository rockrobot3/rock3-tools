// SPDX-License-Identifier: Apache-2.0
//! 局域网 WebSocket 服务端最小实现（RFC 6455 握手 + 非分片文本/二进制帧 + 心跳/关闭）。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rr_gateway_proto::{rr3_ws_accept, RR3_WS_ACCEPT_LEN};

const RR3_WS_MAX_PAYLOAD: usize = 2048;
const RR3_WS_HEAD_MAX: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum Rr3WsMsg {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

pub struct Rr3WsConn {
    rd: TcpStream,
    tx: Rr3WsTx,
}

/// 连接发送端句柄（可跨线程持有）：所有下行帧经同一写锁串行化，杜绝帧交错。
#[derive(Clone)]
pub struct Rr3WsTx {
    wr: Arc<Mutex<TcpStream>>,
}

impl Rr3WsTx {
    fn rr3_frame(&self, op: u8, payload: &[u8], what: &str) -> Result<(), String> {
        let wire =
            rr3_frame_wire(op, payload).map_err(|e| format!("WebSocket {what}写失败: {e}"))?;
        let mut wr = self.wr.lock().map_err(|_| "Ws写锁中毒".to_string())?;
        rr3_write_wire(&mut wr, &wire).map_err(|e| format!("WebSocket {what}写失败: {e}"))
    }

    pub fn rr3_bin(&self, b: &[u8]) -> Result<(), String> {
        self.rr3_frame(0x2, b, "二进制帧")
    }
}

fn rr3_io_cfg(stream: &TcpStream, read_s: u64) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(read_s)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
}

fn rr3_accept_resp(key: &str) -> String {
    let mut acc = [0u8; RR3_WS_ACCEPT_LEN];
    let n = rr3_ws_accept(key, &mut acc).unwrap_or(0);
    let got = String::from_utf8_lossy(&acc[..n]);
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {got}\r\n\r\n"
    )
}

impl Rr3WsConn {
    pub fn rr3_accept(mut stream: TcpStream) -> Result<Self, String> {
        rr3_io_cfg(&stream, 10);
        let req = rr3_read_head(&mut stream)?;
        let key = rr3_ws_check(&req)?;
        let mut wr = stream
            .try_clone()
            .map_err(|e| format!("Ws连接克隆失败: {e}"))?;
        wr.write_all(rr3_accept_resp(&key).as_bytes())
            .map_err(|e| format!("Ws握手应答写失败: {e}"))?;
        rr3_io_cfg(&stream, 120);
        let tx = Rr3WsTx {
            wr: Arc::new(Mutex::new(wr)),
        };
        Ok(Self { rd: stream, tx })
    }

    pub fn rr3_read(&mut self) -> Result<Rr3WsMsg, String> {
        loop {
            let Some((op, fin, data)) = rr3_frame_read(&mut self.rd)? else {
                return Ok(Rr3WsMsg::Close);
            };
            if !fin | (op == 0) {
                return Err("不支持 WebSocket 分片帧".to_string());
            }
            if let Some(msg) = self.rr3_ctrl(op, data)? {
                return Ok(msg);
            }
        }
    }

    fn rr3_ctrl(&mut self, op: u8, data: Vec<u8>) -> Result<Option<Rr3WsMsg>, String> {
        if op == 0x2 {
            return Ok(Some(Rr3WsMsg::Binary(data)));
        }
        if op == 0x1 {
            let s = String::from_utf8(data).map_err(|_| "WebSocket 文本帧非 UTF-8".to_string())?;
            return Ok(Some(Rr3WsMsg::Text(s)));
        }
        self.rr3_ctrl2(op, data)
    }

    fn rr3_ctrl2(&mut self, op: u8, data: Vec<u8>) -> Result<Option<Rr3WsMsg>, String> {
        if op == 0x8 {
            if data.len() == 1 {
                return Err("Ws Close 帧负载长度不得为 1".to_string());
            }
            let _ = self.tx.rr3_frame(0x8, &[], "close");
            return Ok(Some(Rr3WsMsg::Close));
        }
        if op == 0x9 {
            self.tx.rr3_frame(0xA, &data, "pong")?;
            return Ok(None);
        }
        if op == 0xA {
            return Ok(None);
        }
        Err(format!("未知 WebSocket opcode=0x{op:x}"))
    }

    pub fn rr3_bin(&mut self, b: &[u8]) -> Result<(), String> {
        self.tx.rr3_bin(b)
    }

    pub fn rr3_tx(&self) -> Rr3WsTx {
        self.tx.clone()
    }
}

fn rr3_read_head(stream: &mut TcpStream) -> Result<String, String> {
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while buf.len() < RR3_WS_HEAD_MAX {
        stream
            .read_exact(&mut byte)
            .map_err(|e| format!("Ws握手请求读取失败: {e}"))?;
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            return String::from_utf8(buf).map_err(|_| "Ws握手请求非 UTF-8".to_string());
        }
    }
    Err("Ws握手请求头超 4KB".to_string())
}

fn rr3_hdr_val(head: &str, name: &str) -> Option<String> {
    for line in head.split("\r\n").skip(1) {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case(name) {
            return Some(v.trim().to_string());
        }
    }
    None
}

fn rr3_ws_line(head: &str) -> Result<(), String> {
    let first = head.split("\r\n").next().unwrap_or("");
    if !first.starts_with("GET ") | !first.contains("HTTP/1.1") {
        return Err("Ws握手须为 GET HTTP/1.1".to_string());
    }
    Ok(())
}

fn rr3_ws_ver(head: &str) -> Result<(), String> {
    let ver = rr3_hdr_val(head, "sec-websocket-version").unwrap_or_default();
    if ver.trim() == "13" {
        return Ok(());
    }
    Err(format!("Ws版本非 13（实际 {ver:?}）"))
}

fn rr3_ws_key(head: &str) -> Result<String, String> {
    let key = rr3_hdr_val(head, "sec-websocket-key").unwrap_or_default();
    if key.is_empty() | (key.len() > 128) | !key.is_ascii() {
        return Err("Ws握手缺合法 Sec-WebSocket-Key".to_string());
    }
    Ok(key)
}

fn rr3_ws_conn(head: &str) -> Result<(), String> {
    let conn = rr3_hdr_val(head, "connection").unwrap_or_default();
    if conn
        .split(',')
        .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
    {
        return Ok(());
    }
    Err("Ws握手缺 Connection: Upgrade".to_string())
}

fn rr3_ws_check(head: &str) -> Result<String, String> {
    rr3_ws_line(head)?;
    let up = rr3_hdr_val(head, "upgrade").unwrap_or_default();
    if !up.eq_ignore_ascii_case("websocket") {
        return Err("Ws握手缺 Upgrade: websocket".to_string());
    }
    rr3_ws_conn(head)?;
    rr3_ws_ver(head)?;
    rr3_ws_key(head)
}

fn rr3_len_read(stream: &mut TcpStream, n: usize) -> Result<usize, String> {
    let mut b = [0u8; 8];
    stream
        .read_exact(&mut b[..n])
        .map_err(|e| format!("Ws帧长度读取失败: {e}"))?;
    Ok(b[..n]
        .iter()
        .fold(0usize, |a, &x| (a << 8) | usize::from(x)))
}

fn rr3_len_of(stream: &mut TcpStream, len7: u8) -> Result<usize, String> {
    if len7 <= 125 {
        return Ok(len7 as usize);
    }
    let n = if len7 == 126 { 2 } else { 8 };
    let len = rr3_len_read(stream, n)?;
    if len > RR3_WS_MAX_PAYLOAD {
        return Err(format!("Ws帧负载超上限（{len} > {RR3_WS_MAX_PAYLOAD}）"));
    }
    Ok(len)
}

fn rr3_frame_head(stream: &mut TcpStream) -> Result<Option<[u8; 2]>, String> {
    let mut h = [0u8; 2];
    match stream.read(&mut h[..1]) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) => return Err(format!("Ws帧头读取失败: {e}")),
    }
    stream
        .read_exact(&mut h[1..])
        .map_err(|e| format!("Ws帧头读取失败: {e}"))?;
    Ok(Some(h))
}

fn rr3_head_parse(stream: &mut TcpStream, h: [u8; 2]) -> Result<(u8, bool, usize), String> {
    let op = h[0] & 0x0F;
    if h[0] & 0x70 != 0 {
        return Err(format!(
            "Ws帧 RSV 位非零（首字节 0x{:02x}，未协商扩展）",
            h[0]
        ));
    }
    if h[1] & 0x80 == 0 {
        return Err("Ws客户端帧未加掩码".to_string());
    }
    let len = rr3_len_of(stream, h[1] & 0x7F)?;
    if (op & 0x08 != 0) & (len > 125) {
        return Err(format!("Ws 控制帧负载超 125B（op=0x{op:x} len={len}）"));
    }
    Ok((op, h[0] & 0x80 != 0, len))
}

fn rr3_frame_read(stream: &mut TcpStream) -> Result<Option<(u8, bool, Vec<u8>)>, String> {
    let Some(h) = rr3_frame_head(stream)? else {
        return Ok(None);
    };
    let (op, fin, len) = rr3_head_parse(stream, h)?;
    let mut mask = [0u8; 4];
    stream
        .read_exact(&mut mask)
        .map_err(|e| format!("Ws掩码读取失败: {e}"))?;
    let mut data = vec![0u8; len];
    stream
        .read_exact(&mut data)
        .map_err(|e| format!("Ws帧负载读取失败: {e}"))?;
    rr3_apply_mask(&mut data, mask);
    Ok(Some((op, fin, data)))
}

fn rr3_apply_mask(data: &mut [u8], mask: [u8; 4]) {
    for (i, b) in data.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
}

const RR3_WS_OUT_MAX: usize = 65_535;

fn rr3_frame_wire(op: u8, payload: &[u8]) -> Result<Vec<u8>, String> {
    if payload.len() > RR3_WS_OUT_MAX {
        return Err(format!(
            "Ws 下行负载超 64KiB 上限（{}B，长度域会回绕）",
            payload.len()
        ));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.push(0x80 | (op & 0x0F));
    if payload.len() < 126 {
        out.push(payload.len() as u8);
    } else {
        out.push(126);
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    out.extend_from_slice(payload);
    Ok(out)
}

fn rr3_write_wire(stream: &mut TcpStream, wire: &[u8]) -> std::io::Result<()> {
    stream.write_all(wire)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::rr3_frame_wire;

    #[test]
    fn wire_len_and_cap() {
        let small = rr3_frame_wire(0x2, b"ab").unwrap();
        assert_eq!(small, vec![0x82, 0x02, b'a', b'b']);
        let mid = rr3_frame_wire(0x2, &[0u8; 200]).unwrap();
        assert_eq!(&mid[..4], &[0x82, 126, 0, 200]);
        let big = rr3_frame_wire(0x2, &vec![0u8; 65_535]).unwrap();
        assert_eq!(&big[..4], &[0x82, 126, 0xFF, 0xFF]);
        assert!(
            rr3_frame_wire(0x2, &vec![0u8; 65_536]).is_err(),
            "超 64KiB 须拒（长度域回绕）"
        );
    }
}
