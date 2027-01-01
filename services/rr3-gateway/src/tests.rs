// SPDX-License-Identifier: Apache-2.0
// 网关端到端单测：真实 TCP+WebSocket（回环）跑通 Hello/Ready → 上行音频断句 →
// 唤醒 Ack / 唤醒命令+动作 → 流式 AudioDown → TurnEnd，以及配对令牌拒收。

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;

use rr_gateway_proto::{
    rr3_gw_audio_up, rr3_gw_decode, rr3_gw_encode, rr3_gw_utter_end, Rr3GwDoa, Rr3GwType,
};
use serde_json::Value;

use crate::cloud::Rr3Voice;
use crate::config::{rr3_cfg_parse, Rr3GwCfg};
use crate::session::Rr3Session;
use crate::ws::Rr3WsConn;

struct Rr3FakeVoice {
    asr: VecDeque<String>,
    chat: String,
    tts: Vec<u8>,
}

impl Rr3Voice for Rr3FakeVoice {
    fn rr3_asr(&mut self, _pcm: &[u8]) -> Result<String, String> {
        self.asr
            .pop_front()
            .ok_or_else(|| "假 ASR 队列空".to_string())
    }

    fn rr3_chat(&mut self, text: &str) -> Result<String, String> {
        Ok(format!("{}：{}", self.chat, text))
    }

    fn rr3_tts(&mut self, _text: &str) -> Result<Vec<u8>, String> {
        Ok(self.tts.clone())
    }
}

fn rr3_cfg(token: Option<&str>) -> Arc<Rr3GwCfg> {
    let mut map = HashMap::new();
    map.insert("RR3_CLOUD_API_KEY".to_string(), "sk-test".to_string());
    if let Some(t) = token {
        map.insert("RR3_GATEWAY_TOKEN".to_string(), t.to_string());
    }
    Arc::new(rr3_cfg_parse(move |k| map.get(k).cloned()).unwrap())
}

fn rr3_serve_one(cfg: Arc<Rr3GwCfg>, voice: Rr3FakeVoice) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut conn = Rr3WsConn::rr3_accept(stream).unwrap();
        let mut voice = voice;
        let mut sess = Rr3Session::rr3_new(cfg, 1);
        sess.rr3_run(&mut conn, &mut voice).unwrap();
    });
    (addr, handle)
}

fn rr3_client(addr: SocketAddr) -> TcpStream {
    let mut s = TcpStream::connect(addr).unwrap();
    let req = "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\n\
               Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
               Sec-WebSocket-Version: 13\r\n\r\n";
    s.write_all(req.as_bytes()).unwrap();
    let mut resp = Vec::new();
    let mut b = [0u8; 1];
    while !resp.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b).unwrap();
        resp.push(b[0]);
    }
    let text = String::from_utf8(resp).unwrap();
    assert!(text.starts_with("HTTP/1.1 101 "), "{text}");
    assert!(text.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{text}");
    s
}

fn rr3_send_hdr(s: &mut TcpStream, b0: u8, p: &[u8]) {
    let mut f = vec![b0];
    if p.len() < 126 {
        f.push(0x80 | p.len() as u8);
    } else {
        f.push(0x80 | 126);
        f.extend_from_slice(&(p.len() as u16).to_be_bytes());
    }
    let mask = [0x11u8, 0x22, 0x33, 0x44];
    f.extend_from_slice(&mask);
    for (i, b) in p.iter().enumerate() {
        f.push(*b ^ mask[i % 4]);
    }
    s.write_all(&f).unwrap();
    s.flush().unwrap();
}

fn rr3_send(s: &mut TcpStream, op: u8, p: &[u8]) {
    rr3_send_hdr(s, 0x80 | op, p);
}

fn rr3_recv(s: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).unwrap();
    assert_eq!(h[0] & 0x80, 0x80);
    assert_eq!(h[1] & 0x80, 0, "服务端帧不得加掩码");
    let len = match h[1] & 0x7F {
        126 => {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).unwrap();
            u16::from_be_bytes(b) as usize
        }
        127 => panic!("测试帧无需 64 位长度"),
        v => v as usize,
    };
    let mut p = vec![0u8; len];
    s.read_exact(&mut p).unwrap();
    (h[0] & 0x0F, p)
}

fn rr3_send_gw(s: &mut TcpStream, kind: Rr3GwType, seq: u16, payload: &[u8]) {
    let mut buf = [0u8; 1032];
    let n = rr3_gw_encode(kind, seq, payload, &mut buf).unwrap();
    rr3_send(s, 0x2, &buf[..n]);
}

fn rr3_hello(s: &mut TcpStream, payload: &[u8]) -> Value {
    rr3_send_gw(s, Rr3GwType::Hello, 0, payload);
    let (op, p) = rr3_recv(s);
    assert_eq!(op, 0x2);
    let f = rr3_gw_decode(&p).unwrap();
    assert_eq!(f.kind, Rr3GwType::Ready);
    serde_json::from_slice(f.payload).unwrap()
}

fn rr3_turn(s: &mut TcpStream, seq: u16) -> Vec<(Rr3GwType, Value)> {
    let mut pcm = [0u8; 640];
    pcm[0] = 7;
    let mut buf = [0u8; 1032];
    let n = rr3_gw_audio_up(seq, Rr3GwDoa::Center, &pcm, &mut buf).unwrap();
    rr3_send(s, 0x2, &buf[..n]);
    let n = rr3_gw_utter_end(seq, 500, &mut buf).unwrap();
    rr3_send(s, 0x2, &buf[..n]);
    let mut out = Vec::new();
    for _ in 0..16 {
        let (op, p) = rr3_recv(s);
        assert_eq!(op, 0x2);
        let f = rr3_gw_decode(&p).unwrap();
        let v: Value = if matches!(f.kind, Rr3GwType::AudioDown) {
            assert_eq!(f.payload.len(), 640);
            Value::Null
        } else {
            serde_json::from_slice(f.payload).unwrap_or(Value::Null)
        };
        out.push((f.kind, v));
        if f.kind == Rr3GwType::TurnEnd {
            return out;
        }
    }
    panic!("未在 16 帧内收到 TurnEnd");
}

#[test]
fn e2e_wake_ack_and_action() {
    let cfg = rr3_cfg(None);
    let voice = Rr3FakeVoice {
        asr: VecDeque::from(["你好洛克".to_string(), "你好洛克向左".to_string()]),
        chat: "好的".to_string(),
        tts: vec![3u8; 1280],
    };
    let (addr, handle) = rr3_serve_one(cfg, voice);
    let mut s = rr3_client(addr);
    let ready = rr3_hello(&mut s, br#"{"dev":"classic-01","proto":1}"#);
    assert_eq!(ready["chunk"], 640);
    assert_eq!(ready["pcm"], "s16le/16000/mono");
    assert_eq!(ready["wake"], true);

    let frames = rr3_turn(&mut s, 7);
    let down = frames
        .iter()
        .filter(|(k, _)| *k == Rr3GwType::AudioDown)
        .count();
    assert_eq!(down, 2, "1280B 应分 2 个 640B 下行帧");
    let (k, v) = frames.last().unwrap();
    assert_eq!(*k, Rr3GwType::TurnEnd);
    assert_eq!(v["utter"], 7);
    assert_eq!(v["status"], "ok");
    assert_eq!(v["tts_ms"], 40);
    assert!(v["text"].as_str().unwrap().contains("我在呢"), "{v}");

    let frames = rr3_turn(&mut s, 8);
    let acts: Vec<&Value> = frames
        .iter()
        .filter(|(k, _)| *k == Rr3GwType::Action)
        .map(|(_, v)| v)
        .collect();
    assert_eq!(acts.len(), 1, "向左应下发 1 条动作: {frames:?}");
    assert_eq!(acts[0]["kind"], "servo");
    assert_eq!(acts[0]["angle_deg"], 70);
    let (_, v) = frames.last().unwrap();
    assert_eq!(v["status"], "ok");
    assert_eq!(v["text"], "好的：向左");
    drop(s);
    handle.join().unwrap();
}

#[test]
fn followup_refreshes_wake_window() {
    let mut cfg = (*rr3_cfg(None)).clone();
    cfg.wake.followup_ms = 800;
    let voice = Rr3FakeVoice {
        asr: VecDeque::from([
            "你好洛克".to_string(),
            "今天天气怎么样".to_string(),
            "明天呢".to_string(),
        ]),
        chat: "好的".to_string(),
        tts: vec![3u8; 1280],
    };
    let (addr, handle) = rr3_serve_one(Arc::new(cfg), voice);
    let mut s = rr3_client(addr);
    let _ = rr3_hello(&mut s, br#"{"dev":"c1","proto":1}"#);
    let f1 = rr3_turn(&mut s, 1);
    assert_eq!(f1.last().unwrap().1["status"], "ok");
    std::thread::sleep(std::time::Duration::from_millis(500));
    let f2 = rr3_turn(&mut s, 2);
    assert_eq!(f2.last().unwrap().1["status"], "ok");
    std::thread::sleep(std::time::Duration::from_millis(400));
    let f3 = rr3_turn(&mut s, 3);
    assert_eq!(f3.last().unwrap().1["status"], "ok");
    drop(s);
    handle.join().unwrap();
}

#[test]
fn hello_token_reject_and_accept() {
    let cfg = rr3_cfg(Some("tok-1"));
    let voice = Rr3FakeVoice {
        asr: VecDeque::new(),
        chat: String::new(),
        tts: Vec::new(),
    };
    let (addr, handle) = rr3_serve_one(cfg, voice);
    let mut s = rr3_client(addr);
    rr3_send_gw(&mut s, Rr3GwType::Hello, 0, br#"{"dev":"c1","proto":1}"#);
    let (op, p) = rr3_recv(&mut s);
    assert_eq!(op, 0x2);
    let f = rr3_gw_decode(&p).unwrap();
    assert_eq!(f.kind, Rr3GwType::Error);
    let v: Value = serde_json::from_slice(f.payload).unwrap();
    assert_eq!(v["code"], "auth");
    drop(s);
    handle.join().unwrap();

    let cfg = rr3_cfg(Some("tok-1"));
    let voice = Rr3FakeVoice {
        asr: VecDeque::new(),
        chat: String::new(),
        tts: Vec::new(),
    };
    let (addr, handle) = rr3_serve_one(cfg, voice);
    let mut s = rr3_client(addr);
    let ready = rr3_hello(&mut s, br#"{"dev":"c1","proto":1,"token":"tok-1"}"#);
    assert_eq!(ready["session"], "c1");
    drop(s);
    handle.join().unwrap();
}

fn rr3_reject_server() -> (
    SocketAddr,
    std::sync::mpsc::Receiver<Result<String, String>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let r = match Rr3WsConn::rr3_accept(stream) {
            Ok(mut c) => c.rr3_read().map(|_| "ok".to_string()),
            Err(e) => Err(e),
        };
        let _ = tx.send(r);
    });
    (addr, rx)
}

#[test]
fn ws_handshake_and_frame_strict() {
    let (addr, rx) = rr3_reject_server();
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(
        b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\n\
          Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
    )
    .unwrap();
    let mut b = [0u8; 16];
    let _ = s.read(&mut b);
    assert!(rx.recv().unwrap().unwrap_err().contains("Connection"));

    let (addr, rx) = rr3_reject_server();
    let mut s = rr3_client(addr);
    rr3_send_hdr(&mut s, 0xC2, &[1, 2]);
    assert!(rx.recv().unwrap().unwrap_err().contains("RSV"));

    let (addr, rx) = rr3_reject_server();
    let mut s = rr3_client(addr);
    rr3_send_hdr(&mut s, 0x89, &[0u8; 200]);
    assert!(rx.recv().unwrap().unwrap_err().contains("控制帧"));

    let (addr, rx) = rr3_reject_server();
    let mut s = rr3_client(addr);
    rr3_send_hdr(&mut s, 0x88, &[0x03]);
    assert!(rx.recv().unwrap().unwrap_err().contains("Close"));
}

#[test]
fn client_pong_keeps_session_alive() {
    let voice = Rr3FakeVoice {
        asr: VecDeque::from(["你好洛克".to_string()]),
        chat: "好的".to_string(),
        tts: vec![3u8; 640],
    };
    let (addr, handle) = rr3_serve_one(rr3_cfg(None), voice);
    let mut s = rr3_client(addr);
    let _ = rr3_hello(&mut s, br#"{"dev":"c1","proto":1}"#);
    rr3_send_gw(&mut s, Rr3GwType::Pong, 1, b"hb");
    let frames = rr3_turn(&mut s, 9);
    assert_eq!(frames.last().unwrap().1["status"], "ok");
    drop(s);
    handle.join().unwrap();
}

#[test]
fn bad_hello_proto_rejected() {
    let (addr, handle) = rr3_serve_one(
        rr3_cfg(None),
        Rr3FakeVoice {
            asr: VecDeque::new(),
            chat: String::new(),
            tts: Vec::new(),
        },
    );
    let mut s = rr3_client(addr);
    rr3_send_gw(&mut s, Rr3GwType::Hello, 0, br#"{"dev":"c1","proto":2}"#);
    let (_, p) = rr3_recv(&mut s);
    let f = rr3_gw_decode(&p).unwrap();
    assert_eq!(f.kind, Rr3GwType::Error);
    let v: Value = serde_json::from_slice(f.payload).unwrap();
    assert_eq!(v["code"], "bad_hello");
    drop(s);
    handle.join().unwrap();
}
