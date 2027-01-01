// SPDX-License-Identifier: Apache-2.0
//! 单连接会话：Hello 握手 → 音频上行累积 → 断句后 ASR/唤醒/动作/LLM/TTS 编排 → 流式 PCM 回传。

mod beat;
mod turn;

use std::sync::Arc;
use std::time::Instant;

use rr_gateway_proto::{
    rr3_gw_audio_split, rr3_gw_decode, rr3_gw_encode, rr3_gw_text, rr3_gw_utter_ms, Rr3GwDoa,
    Rr3GwFrame, Rr3GwType, RR3_GW_HEADER_LEN, RR3_GW_PCM_CHUNK,
};
use serde_json::{json, Value};

use crate::cloud::Rr3Voice;
use crate::config::Rr3GwCfg;
use crate::ws::{Rr3WsConn, Rr3WsMsg};

use beat::Rr3Beat;

const RR3_UTTER_MAX_PCM: usize = 16000 * 2 * 30;
const RR3_TURN_TEXT_MAX: usize = 180;
const RR3_FRAME_BUF: usize = RR3_GW_HEADER_LEN + 1024;

struct Rr3Utter {
    pcm: Vec<u8>,
    doa: Rr3GwDoa,
    seq: u16,
}

impl Rr3Utter {
    fn rr3_new() -> Self {
        Self {
            pcm: Vec::new(),
            doa: Rr3GwDoa::Unknown,
            seq: 0,
        }
    }
}

pub struct Rr3Session {
    cfg: Arc<Rr3GwCfg>,
    conn_id: u64,
    started: Instant,
    last_wake_ms: Option<u64>,
    down_seq: u16,
    act_seq: u16,
    utter: Rr3Utter,
    beat: Option<Rr3Beat>,
}

fn rr3_eq_ct(a: &str, b: &str) -> bool {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let mut diff = ab.len() ^ bb.len();
    for i in 0..ab.len().max(bb.len()) {
        diff |= usize::from(*ab.get(i).unwrap_or(&0) ^ *bb.get(i).unwrap_or(&0));
    }
    diff == 0
}

fn rr3_cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn rr3_hello_dev(v: &Value) -> Option<&str> {
    let dev = v.get("dev").and_then(Value::as_str).unwrap_or("").trim();
    if dev.is_empty() | (dev.len() > 64) {
        return None;
    }
    Some(dev)
}

fn rr3_ready_json(id: u64) -> Value {
    json!({"session": format!("c{id}"), "pcm": "s16le/16000/mono",
        "chunk": RR3_GW_PCM_CHUNK, "wake": true})
}

fn rr3_err_json(code: &str, msg: &str) -> Value {
    json!({"code": code, "msg": rr3_cut(msg, RR3_TURN_TEXT_MAX)})
}

fn rr3_turn_map(seq: u16, status: &str, extra: Value) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("utter".into(), json!(seq));
    map.insert("status".into(), json!(status));
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            map.insert(k.clone(), v.clone());
        }
    }
    Value::Object(map)
}

fn rr3_too_long(cur: usize, add: usize) -> bool {
    cur + add > RR3_UTTER_MAX_PCM
}

impl Rr3Session {
    pub fn rr3_new(cfg: Arc<Rr3GwCfg>, conn_id: u64) -> Self {
        Self {
            cfg,
            conn_id,
            started: Instant::now(),
            last_wake_ms: None,
            down_seq: 0,
            act_seq: 0,
            utter: Rr3Utter::rr3_new(),
            beat: None,
        }
    }

    fn rr3_log(&self, msg: &str) {
        eprintln!("[gw#{0}] {msg}", self.conn_id);
    }

    fn rr3_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn rr3_send(
        &self,
        conn: &mut Rr3WsConn,
        kind: Rr3GwType,
        seq: u16,
        v: &Value,
    ) -> Result<(), String> {
        let text = serde_json::to_string(v).map_err(|e| format!("JSON 序列化失败: {e}"))?;
        let mut buf = [0u8; RR3_FRAME_BUF];
        let n = rr3_gw_encode(kind, seq, text.as_bytes(), &mut buf)
            .map_err(|e| format!("控制帧编码失败: {}", e.rr3_as_str()))?;
        conn.rr3_bin(&buf[..n])
    }

    fn rr3_err_frame(&self, conn: &mut Rr3WsConn, code: &str, msg: &str) -> Result<(), String> {
        self.rr3_log(&format!("协议错误 code={code} msg={msg}"));
        self.rr3_send(conn, Rr3GwType::Error, 0, &rr3_err_json(code, msg))
    }

    fn rr3_turn_end(
        &self,
        conn: &mut Rr3WsConn,
        seq: u16,
        status: &str,
        extra: Value,
    ) -> Result<(), String> {
        let v = rr3_turn_map(seq, status, extra);
        self.rr3_send(conn, Rr3GwType::TurnEnd, seq, &v)
    }

    fn rr3_hello_tok(&self, conn: &mut Rr3WsConn, dev: &str, v: &Value) -> Result<bool, String> {
        let tok = v.get("token").and_then(Value::as_str);
        if let Some(want) = &self.cfg.token {
            if tok.is_some_and(|got| rr3_eq_ct(want, got)) {
                return Ok(true);
            }
            self.rr3_log(&format!("鉴权拒: dev={dev:?} token 缺失或不符"));
            let _ = self.rr3_err_frame(conn, "auth", "网关配对令牌缺失或不符");
            return Ok(false);
        }
        if tok.is_some() {
            self.rr3_log("提示: 网关未配置配对令牌，忽略客户端所带 token");
        }
        Ok(true)
    }

    fn rr3_hello(&mut self, conn: &mut Rr3WsConn, payload: &[u8]) -> Result<bool, String> {
        let text = rr3_gw_text(payload).map_err(|e| e.rr3_as_str())?;
        let v: Value = serde_json::from_str(text).map_err(|e| format!("Hello JSON 非法: {e}"))?;
        if v.get("proto").and_then(Value::as_u64) != Some(1) {
            return self.rr3_reject(conn, "proto 须为 1");
        }
        let Some(dev) = rr3_hello_dev(&v) else {
            return self.rr3_reject(conn, "dev 须为 1..=64 字节");
        };
        if !self.rr3_hello_tok(conn, dev, &v)? {
            return Ok(false);
        }
        let ready = rr3_ready_json(self.conn_id);
        self.rr3_send(conn, Rr3GwType::Ready, 0, &ready)?;
        self.rr3_log(&format!(
            "握手成功 dev={dev:?} remote_session=c{} wake=你好洛克",
            self.conn_id
        ));
        Ok(true)
    }

    fn rr3_reject(&self, conn: &mut Rr3WsConn, why: &str) -> Result<bool, String> {
        let _ = self.rr3_err_frame(conn, "bad_hello", why);
        Ok(false)
    }

    fn rr3_audio(&mut self, conn: &mut Rr3WsConn, frame: Rr3GwFrame<'_>) -> Result<(), String> {
        let (doa, pcm) = rr3_gw_audio_split(&frame).map_err(|e| e.rr3_as_str())?;
        if rr3_too_long(self.utter.pcm.len(), pcm.len()) {
            self.rr3_log("上行音频超 30s 上限，丢弃当前句");
            self.utter = Rr3Utter::rr3_new();
            return self.rr3_turn_end(
                conn,
                frame.seq,
                "error",
                json!({"code": "utter_too_long", "msg": "上行音频超 30s 上限"}),
            );
        }
        if self.utter.pcm.is_empty() {
            self.utter.seq = frame.seq;
            self.rr3_log(&format!("起句 seq={} doa={doa:?}", frame.seq));
        }
        if doa != Rr3GwDoa::Unknown {
            self.utter.doa = doa;
        }
        self.utter.pcm.extend_from_slice(pcm);
        Ok(())
    }

    fn rr3_utter(
        &mut self,
        conn: &mut Rr3WsConn,
        voice: &mut dyn Rr3Voice,
        frame: Rr3GwFrame<'_>,
    ) -> Result<bool, String> {
        let dur = rr3_gw_utter_ms(frame.payload)
            .map_err(|e| format!("断句帧时长非法: {}", e.rr3_as_str()))?;
        self.rr3_turn(conn, frame.seq, dur, voice)?;
        Ok(true)
    }

    fn rr3_pong(&mut self, conn: &mut Rr3WsConn, frame: Rr3GwFrame<'_>) -> Result<bool, String> {
        let mut out = [0u8; RR3_FRAME_BUF];
        let n = rr3_gw_encode(Rr3GwType::Pong, frame.seq, frame.payload, &mut out)
            .map_err(|e| format!("Pong 编码失败: {}", e.rr3_as_str()))?;
        conn.rr3_bin(&out[..n])?;
        Ok(true)
    }

    fn rr3_frame(
        &mut self,
        conn: &mut Rr3WsConn,
        voice: &mut dyn Rr3Voice,
        frame: Rr3GwFrame<'_>,
    ) -> Result<bool, String> {
        if frame.kind == Rr3GwType::AudioUp {
            self.rr3_audio(conn, frame)?;
            return Ok(true);
        }
        if frame.kind == Rr3GwType::UtterEnd {
            return self.rr3_utter(conn, voice, frame);
        }
        if frame.kind == Rr3GwType::Ping {
            return self.rr3_pong(conn, frame);
        }
        if frame.kind == Rr3GwType::Pong {
            return Ok(true);
        }
        let m = format!("客户端不得发送类型 {:?}", frame.kind);
        self.rr3_err_frame(conn, "bad_type", &m)?;
        Ok(false)
    }

    fn rr3_step(
        &mut self,
        conn: &mut Rr3WsConn,
        voice: &mut dyn Rr3Voice,
        buf: &[u8],
        hello: &mut bool,
    ) -> Result<bool, String> {
        let frame = match rr3_gw_decode(buf) {
            Ok(f) => f,
            Err(e) => {
                self.rr3_err_frame(conn, "bad_frame", e.rr3_as_str())?;
                return Ok(false);
            }
        };
        if !*hello {
            return self.rr3_first(conn, frame, hello);
        }
        self.rr3_frame(conn, voice, frame)
    }

    fn rr3_first(
        &mut self,
        conn: &mut Rr3WsConn,
        frame: Rr3GwFrame<'_>,
        hello: &mut bool,
    ) -> Result<bool, String> {
        if frame.kind != Rr3GwType::Hello {
            self.rr3_err_frame(conn, "need_hello", "首帧须为 Hello")?;
            return Ok(false);
        }
        if !self.rr3_hello(conn, frame.payload)? {
            return Ok(false);
        }
        *hello = true;
        Ok(true)
    }

    fn rr3_bad_text(&self, conn: &mut Rr3WsConn) -> Result<(), String> {
        self.rr3_err_frame(conn, "bad_frame", "协议帧须为二进制 RRGW 帧")
    }

    pub fn rr3_run(
        &mut self,
        conn: &mut Rr3WsConn,
        voice: &mut dyn Rr3Voice,
    ) -> Result<(), String> {
        let mut hello = false;
        loop {
            let msg = conn.rr3_read()?;
            if let Rr3WsMsg::Close = msg {
                self.rr3_log("客户端关闭连接");
                return Ok(());
            }
            let Rr3WsMsg::Binary(buf) = msg else {
                return self.rr3_bad_text(conn);
            };
            if !self.rr3_step(conn, voice, &buf, &mut hello)? {
                return Ok(());
            }
            if hello & self.beat.is_none() {
                self.beat = Some(Rr3Beat::rr3_start(conn.rr3_tx(), self.conn_id));
            }
        }
    }
}
