// SPDX-License-Identifier: Apache-2.0
//! 局域网 WebSocket 客户端传输层：TCP 连接、RFC 6455 握手（共享协议层摘要/请求/
//! 应答校验）、客户端掩码二进制帧、100ms 轮询读（服务端控制帧就地应答）。
//!
//! 只支持 `ws://`（无 TLS）与单帧负载 ≤ [`RR3_WS_MAX_PAYLOAD`]；任何协议漂移
//! 一律返回 Err 由会话循环断线重连，不在半坏连接上继续收发。

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use rr_gateway_proto::{
    rr3_b64, rr3_ws_ext_n, rr3_ws_frame_dec, rr3_ws_frame_put, rr3_ws_h2, rr3_ws_len, rr3_ws_ok,
    rr3_ws_req,
};

/// 连接/握手超时（秒级：局域网内对端无响应即换路，不无限挂死）。
const RR3_GW_CONN_MS: u64 = 5_000;
/// 会话轮询读超时（10 Hz 轮转：排空上行队列 + 续心跳的节拍上界）。
const RR3_GW_POLL_MS: u64 = 100;
/// 握手应答头上限（含状态行与 Accept 头，正常 <256B）。
const RR3_GW_HEAD_MAX: usize = 2048;
/// 客户端发送缓冲（WS 头 14B + 应用帧上限 1032B + 余量）。
const RR3_GW_TX_CAP: usize = 1100;

/// 单次轮询结果：`Idle` = 超时无应用帧；`Bin` = 服务端二进制应用帧负载。
pub(super) enum Rr3WsPoll {
    Bin(Vec<u8>),
    Idle,
}

/// 已握手 WebSocket 客户端连接（单线程独占；BufReader 保住握手多读的帧字节）。
pub(super) struct Rr3WsCli {
    rd: BufReader<TcpStream>,
    tx: Vec<u8>,
}

/// 建链并完成 WS 握手（失败路径全部带可定位原因）。
pub(super) fn rr3_gw_connect(host: &str, port: u16) -> Result<Rr3WsCli, String> {
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("解析 [{host}]:{port} 失败: {e}"))?
        .next()
        .ok_or_else(|| format!("解析 [{host}]:{port} 无可用地址"))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(RR3_GW_CONN_MS))
        .map_err(|e| format!("TCP 连接 [{host}]:{port} 失败: {e}"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(RR3_GW_CONN_MS)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(RR3_GW_CONN_MS)));
    let mut cli = Rr3WsCli {
        rd: BufReader::new(stream),
        tx: vec![0u8; RR3_GW_TX_CAP],
    };
    rr3_gw_upgrade(&mut cli, host, port)?;
    let _ = cli
        .rd
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(RR3_GW_POLL_MS)));
    Ok(cli)
}

fn rr3_gw_upgrade(cli: &mut Rr3WsCli, host: &str, port: u16) -> Result<(), String> {
    let Ok(key) = rr3_gw_key() else {
        return Err("握手 key 编码失败".into());
    };
    let mut req = [0u8; 256];
    let Ok(n) = rr3_ws_req(host, port, "/ws", &key, &mut req) else {
        return Err("握手请求构造失败（缓冲不足）".into());
    };
    cli.rd
        .get_mut()
        .write_all(&req[..n])
        .map_err(|e| format!("握手请求写失败: {e}"))?;
    let resp = rr3_gw_read_head(&mut cli.rd)?;
    if !rr3_ws_ok(&resp, &key) {
        return Err(format!("握手应答非法（{}B，Accept 不匹配）", resp.len()));
    }
    Ok(())
}

fn rr3_gw_key() -> Result<String, String> {
    let mut raw = [0u8; 16];
    raw.chunks_mut(4).for_each(|c| {
        c.copy_from_slice(&crate::state::esp_random_u32().to_le_bytes());
    });
    let mut out = [0u8; 24];
    let n = rr3_b64(&raw, &mut out).map_err(|e| e.rr3_as_str().to_string())?;
    String::from_utf8(out[..n].to_vec()).map_err(|_| "握手 key 编码失败".to_string())
}

fn rr3_gw_read_head(rd: &mut BufReader<TcpStream>) -> Result<Vec<u8>, String> {
    let mut buf = Vec::with_capacity(256);
    while buf.len() < RR3_GW_HEAD_MAX {
        let n = rd
            .read_until(b'\n', &mut buf)
            .map_err(|e| format!("握手应答读失败: {e}"))?;
        if n == 0 {
            return Err("握手应答提前 EOF".into());
        }
        if buf.ends_with(b"\r\n\r\n") {
            return Ok(buf);
        }
    }
    Err("握手应答头超 2KB".into())
}

fn rr3_gw_mask() -> [u8; 4] {
    let r = crate::state::esp_random_u32();
    [
        (r as u8) | 1,
        (r >> 8) as u8,
        (r >> 16) as u8,
        (r >> 24) as u8,
    ]
}

impl Rr3WsCli {
    /// 发送一条客户端掩码帧（op 0x2 二进制应用帧 / 0xA Pong 控制帧）。
    pub(super) fn rr3_ws_send(&mut self, op: u8, payload: &[u8]) -> Result<(), String> {
        let mask = rr3_gw_mask();
        let n = rr3_ws_frame_put(op, payload, Some(mask), &mut self.tx)
            .map_err(|e| format!("WS 帧编码失败: {}", e.rr3_as_str()))?;
        let st = self.rd.get_mut();
        st.write_all(&self.tx[..n])
            .map_err(|e| format!("WS 写失败: {e}"))?;
        st.flush().map_err(|e| format!("WS flush 失败: {e}"))
    }

    /// 100ms 轮询：收服务端二进制帧；超时回 Idle；Ping/Pong 就地处理；Close/EOF 报错。
    pub(super) fn rr3_ws_poll(&mut self) -> Result<Rr3WsPoll, String> {
        let Some((op, payload)) = self.rr3_ws_read()? else {
            return Ok(Rr3WsPoll::Idle);
        };
        if op == 0x2 {
            return Ok(Rr3WsPoll::Bin(payload));
        }
        if op == 0x9 {
            return self.rr3_ws_send(0xA, &payload).map(|()| Rr3WsPoll::Idle);
        }
        if op == 0xA {
            return Ok(Rr3WsPoll::Idle);
        }
        if op == 0x8 {
            return Err("网关发送 Close".into());
        }
        Err(format!("收到非预期 WS 帧 op=0x{op:x}"))
    }

    fn rr3_byte_first(&mut self) -> Result<Option<u8>, String> {
        let mut b = [0u8; 1];
        match self.rd.read(&mut b) {
            Ok(0) => Err("网关关闭连接".into()),
            Ok(_) => Ok(Some(b[0])),
            Err(e) => {
                let soft = matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                );
                if soft {
                    Ok(None)
                } else {
                    Err(format!("WS 读失败: {e}"))
                }
            }
        }
    }

    fn rr3_read_exact(&mut self, buf: &mut [u8], what: &str) -> Result<(), String> {
        self.rd
            .read_exact(buf)
            .map_err(|e| format!("WS {what}读失败: {e}"))
    }

    fn rr3_ws_head(&mut self) -> Result<Option<(Vec<u8>, usize, usize)>, String> {
        let Some(b0) = self.rr3_byte_first()? else {
            return Ok(None);
        };
        let mut raw = vec![0u8; 2];
        raw[0] = b0;
        self.rr3_read_exact(&mut raw[1..], "帧头")?;
        let head =
            rr3_ws_h2(raw[0], raw[1]).map_err(|e| format!("WS 帧头非法: {}", e.rr3_as_str()))?;
        let ext_n = rr3_ws_ext_n(head.len7);
        let head_n = 2 + ext_n;
        raw.resize(head_n, 0);
        self.rr3_read_exact(&mut raw[2..], "长度")?;
        let len = rr3_ws_len(head.len7, &raw[2..])
            .map_err(|e| format!("WS 长度非法: {}", e.rr3_as_str()))?;
        Ok(Some((raw, head_n, len)))
    }

    fn rr3_ws_read(&mut self) -> Result<Option<(u8, Vec<u8>)>, String> {
        let Some((mut raw, head_n, len)) = self.rr3_ws_head()? else {
            return Ok(None);
        };
        raw.resize(head_n + len, 0);
        self.rr3_read_exact(&mut raw[head_n..], "负载")?;
        let frame = rr3_ws_frame_dec(&mut raw, false)
            .map_err(|e| format!("WS 帧解码失败: {}", e.rr3_as_str()))?;
        Ok(Some((frame.op, frame.payload.to_vec())))
    }
}
