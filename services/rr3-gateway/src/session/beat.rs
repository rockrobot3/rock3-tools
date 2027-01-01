// SPDX-License-Identifier: Apache-2.0
//! 服务端应用层心跳：握手就绪后每 4s 下发一条 Ping，客户端回 Pong 并刷新
//! 静默窗；单线程会话阻塞在云端重试期间仍保持链路活性。

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use rr_gateway_proto::{rr3_gw_encode, Rr3GwType};

use crate::ws::Rr3WsTx;

const RR3_BEAT_MS: u64 = 4_000;

/// 心跳句柄：Drop 即通知心跳线程退出（连接结束不遗留线程）。
pub struct Rr3Beat {
    stop: Sender<()>,
}

impl Rr3Beat {
    pub fn rr3_start(tx: Rr3WsTx, conn_id: u64) -> Self {
        let (stop, rx) = channel::<()>();
        let spawned = thread::Builder::new()
            .name(format!("beat-{conn_id}"))
            .spawn(move || rr3_beat_run(tx, rx, Duration::from_millis(RR3_BEAT_MS)));
        if let Err(e) = spawned {
            eprintln!("[gw#{conn_id}] 心跳线程起栈失败: {e}");
        }
        Self { stop }
    }
}

impl Drop for Rr3Beat {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

fn rr3_beat_run(tx: Rr3WsTx, rx: Receiver<()>, wait: Duration) {
    let mut seq: u16 = 0;
    loop {
        match rx.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        seq = seq.wrapping_add(1);
        let mut buf = [0u8; 16];
        let Ok(n) = rr3_gw_encode(Rr3GwType::Ping, seq, b"hb", &mut buf) else {
            return;
        };
        if tx.rr3_bin(&buf[..n]).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ws::Rr3WsConn;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn heartbeat_sends_ping_and_stops() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let conn = Rr3WsConn::rr3_accept(stream).unwrap();
            (conn.rr3_tx(), conn)
        });
        let mut c = TcpStream::connect(addr).unwrap();
        c.write_all(
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\n\
              Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
              Sec-WebSocket-Version: 13\r\n\r\n",
        )
        .unwrap();
        let mut resp = [0u8; 256];
        let n = c.read(&mut resp).unwrap();
        assert!(String::from_utf8_lossy(&resp[..n]).starts_with("HTTP/1.1 101 "));
        let (tx, conn) = srv.join().unwrap();
        let (stop, rx) = channel::<()>();
        let h = thread::spawn(move || rr3_beat_run(tx, rx, Duration::from_millis(50)));
        let mut hdr = [0u8; 2];
        c.read_exact(&mut hdr).unwrap();
        assert_eq!(hdr[0], 0x82, "心跳须为二进制帧");
        let mut body = vec![0u8; usize::from(hdr[1] & 0x7F)];
        c.read_exact(&mut body).unwrap();
        let f = rr_gateway_proto::rr3_gw_decode(&body).unwrap();
        assert_eq!(f.kind, Rr3GwType::Ping);
        drop(stop);
        h.join().unwrap();
        drop(conn);
    }
}
