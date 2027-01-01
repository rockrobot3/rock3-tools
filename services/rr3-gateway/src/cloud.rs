// SPDX-License-Identifier: Apache-2.0
//! 网关云端编排：复用 rr-cloud-proto 的请求体/重试策略与响应解析。
//! 传输层只做一次 HTTP 收发（ureq），重试/退避/超时由契约策略统一裁决。

use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rr_cloud_proto::{
    rr3_asr_text, rr3_chat_body, rr3_cloud_call, rr3_cloud_fail, rr3_multipart_body,
    rr3_policy_asr, rr3_policy_host, rr3_reply_text, rr3_tts_body, Rr3CloudPolicy, Rr3CloudReq,
    Rr3CloudResp, Rr3NeverCancel, Rr3Sleeper, Rr3Transport, Rr3TransportErr, Rr3TransportError,
    RR3_CONTRACT_LLM_MAX_TOKENS,
};

use crate::config::{Rr3Ep, Rr3GwCfg};

const RR3_SYSTEM_PROMPT: &str =
    "你是一个中文语音助手，回答要口语化、简短，一般不超过50个字，不要用列表、符号和表情。";
const RR3_ASR_LANG: &str = "zh";
const RR3_ASR_GAIN: i32 = 4;
const RR3_TTS_VOICE_SUFFIX: &str = ":bella";
const RR3_ASR_CAP: usize = 256 * 1024;
const RR3_LLM_CAP: usize = 256 * 1024;
const RR3_TTS_CAP: usize = 4 * 1024 * 1024;
const RR3_HISTORY_MAX: usize = 8;

pub trait Rr3Voice {
    fn rr3_asr(&mut self, pcm: &[u8]) -> Result<String, String>;
    fn rr3_chat(&mut self, text: &str) -> Result<String, String>;
    fn rr3_tts(&mut self, text: &str) -> Result<Vec<u8>, String>;
}

struct Rr3Sleep;

impl Rr3Sleeper for Rr3Sleep {
    fn rr3_sleep(&mut self, ms: u32) {
        std::thread::sleep(Duration::from_millis(u64::from(ms)));
    }
}

struct Rr3Ureq {
    url: String,
    ctype: String,
    key: String,
    cap: usize,
}

fn rr3_agent(timeout_ms: u32) -> ureq::Agent {
    let dur = Duration::from_millis(u64::from(timeout_ms.max(50)));
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(dur)
        .timeout_read(dur)
        .timeout_write(dur)
        .timeout(dur)
        .build()
}

fn rr3_cap_ok(buf: &[u8], cap: usize) -> Result<(), Rr3TransportErr> {
    if buf.len() > cap {
        return Err(Rr3TransportErr::Fatal(format!("云端应答超上限（>{cap}B）")));
    }
    Ok(())
}

fn rr3_read_cap(resp: ureq::Response, cap: usize) -> Result<Vec<u8>, Rr3TransportErr> {
    let mut buf = Vec::new();
    resp.into_reader()
        .take(cap as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| Rr3TransportErr::Network(format!("云端应答读取失败: {e}")))?;
    rr3_cap_ok(&buf, cap)?;
    Ok(buf)
}

fn rr3_send_err(url: &str, t: ureq::Transport) -> Rr3TransportErr {
    if t.kind() == ureq::ErrorKind::Io {
        return Rr3TransportErr::Timeout;
    }
    Rr3TransportErr::Network(format!("云端不可达 {url}: {t}"))
}

fn rr3_status_resp(
    code: u16,
    resp: ureq::Response,
    cap: usize,
) -> Result<Rr3CloudResp, Rr3TransportErr> {
    Ok(Rr3CloudResp {
        status: i32::from(code),
        body: rr3_read_cap(resp, cap)?,
    })
}

impl Rr3Transport for Rr3Ureq {
    fn rr3_send(&mut self, req: &Rr3CloudReq) -> Result<Rr3CloudResp, Rr3TransportErr> {
        let agent = rr3_agent(req.timeout_ms);
        let call = agent
            .post(&self.url)
            .set("Authorization", &rr3_auth(&self.key))
            .set("Content-Type", &self.ctype);
        let resp = match call.send_bytes(&req.body) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                return rr3_status_resp(code, r, self.cap);
            }
            Err(ureq::Error::Transport(t)) => return Err(rr3_send_err(&self.url, t)),
        };
        Ok(Rr3CloudResp {
            status: i32::from(resp.status()),
            body: rr3_read_cap(resp, self.cap)?,
        })
    }
}

fn rr3_auth(key: &str) -> String {
    format!("Bearer {}", key.trim())
}

struct Rr3Wire {
    url: String,
    ctype: String,
    cap: usize,
}

fn rr3_trans(ep: &Rr3Ep, wire: Rr3Wire) -> Rr3Ureq {
    Rr3Ureq {
        url: wire.url,
        ctype: wire.ctype,
        key: ep.key.clone(),
        cap: wire.cap,
    }
}

fn rr3_wire_asr(ep: &Rr3Ep, boundary: &str) -> Rr3Wire {
    Rr3Wire {
        url: format!("{}/v1/audio/transcriptions", ep.base),
        ctype: format!("multipart/form-data; boundary={boundary}"),
        cap: RR3_ASR_CAP,
    }
}

fn rr3_wire_chat(ep: &Rr3Ep) -> Rr3Wire {
    Rr3Wire {
        url: format!("{}/chat/completions", ep.base),
        ctype: "application/json".to_string(),
        cap: RR3_LLM_CAP,
    }
}

fn rr3_wire_tts(ep: &Rr3Ep) -> Rr3Wire {
    Rr3Wire {
        url: format!("{}/v1/audio/speech", ep.base),
        ctype: "application/json".to_string(),
        cap: RR3_TTS_CAP,
    }
}

fn rr3_msgs(history: &[(String, String)], text: &str) -> Vec<(String, String)> {
    let mut msgs = Vec::with_capacity(history.len() + 2);
    msgs.push(("system".to_string(), RR3_SYSTEM_PROMPT.to_string()));
    msgs.extend(history.iter().cloned());
    msgs.push(("user".to_string(), text.to_string()));
    msgs
}

pub struct Rr3Cloud {
    cfg: Arc<Rr3GwCfg>,
    history: Vec<(String, String)>,
}

impl Rr3Cloud {
    pub fn rr3_new(cfg: Arc<Rr3GwCfg>) -> Self {
        Self {
            cfg,
            history: Vec::new(),
        }
    }

    fn rr3_call(
        &self,
        ep: &Rr3Ep,
        label: &str,
        wire: Rr3Wire,
        body: &[u8],
        policy: Rr3CloudPolicy,
    ) -> Result<Rr3CloudResp, String> {
        let mut trans = rr3_trans(ep, wire);
        let mut sleeper = Rr3Sleep;
        rr3_cloud_call(
            &mut trans,
            &policy,
            label,
            body,
            &Rr3NeverCancel,
            &mut sleeper,
        )
        .map_err(|e| rr3_cloud_fail(label, "网关", &e, policy.max_attempts))
        .map_err(|e: Rr3TransportError| e.raw)
    }
}

impl Rr3Voice for Rr3Cloud {
    fn rr3_asr(&mut self, pcm: &[u8]) -> Result<String, String> {
        let ep = &self.cfg.asr;
        let boundary = rr3_boundary();
        let boosted = rr3_boost_pcm(pcm);
        let body = rr3_multipart_body(&ep.model, &boosted, 16000, &boundary, Some(RR3_ASR_LANG));
        let wire = rr3_wire_asr(ep, &boundary);
        let resp = self.rr3_call(ep, "识别接口", wire, &body, rr3_policy_asr())?;
        rr3_asr_text(&resp.body).map_err(|m| format!("ASR 应答解析失败: {m}"))
    }

    fn rr3_chat(&mut self, text: &str) -> Result<String, String> {
        let ep = &self.cfg.llm;
        let text = text.trim();
        if text.is_empty() {
            return Err("对话文本为空".to_string());
        }
        let msgs = rr3_msgs(&self.history, text);
        let body = rr3_chat_body(&ep.model, &msgs, RR3_CONTRACT_LLM_MAX_TOKENS);
        let wire = rr3_wire_chat(ep);
        let resp = self.rr3_call(ep, "对话接口", wire, &body, rr3_policy_host())?;
        let reply = rr3_reply_text(&resp.body)
            .ok_or_else(|| "LLM 应答缺 choices[0].message.content".to_string())?;
        if reply.trim().is_empty() {
            return Err("LLM 应答文本为空".to_string());
        }
        self.rr3_push_history(text, &reply);
        Ok(reply)
    }

    fn rr3_tts(&mut self, text: &str) -> Result<Vec<u8>, String> {
        let ep = &self.cfg.tts;
        let voice = format!("{}{RR3_TTS_VOICE_SUFFIX}", ep.model);
        let body = rr3_tts_body(&ep.model, text, &voice, 16000);
        let wire = rr3_wire_tts(ep);
        let resp = self.rr3_call(ep, "合成接口", wire, &body, rr3_policy_host())?;
        rr3_pcm_of(&resp.body)
    }
}

impl Rr3Cloud {
    fn rr3_push_history(&mut self, user: &str, reply: &str) {
        self.history.push(("user".to_string(), user.to_string()));
        self.history
            .push(("assistant".to_string(), reply.to_string()));
        let cut = self.history.len().saturating_sub(RR3_HISTORY_MAX);
        self.history.drain(..cut);
    }
}

fn rr3_pcm_of(body: &[u8]) -> Result<Vec<u8>, String> {
    if body.is_empty() {
        return Err("TTS 应答为空字节（检查模型/音色/账户额度）".to_string());
    }
    if let Some(w) =
        rr_audio_mech::rr3_wav_pcm(body).map_err(|e| format!("TTS WAV 解析失败: {e}"))?
    {
        if w.sample_rate != 16000 || w.channels != 1 {
            return Err(format!(
                "TTS WAV 形制须 16k/mono（实际 {}Hz/{}ch）",
                w.sample_rate, w.channels
            ));
        }
        let pcm = w.data.to_vec();
        return rr3_pcm_ok(pcm);
    }
    rr3_pcm_ok(body.to_vec())
}

fn rr3_pcm_ok(pcm: Vec<u8>) -> Result<Vec<u8>, String> {
    if pcm.is_empty() | (pcm.len() % 2 != 0) {
        return Err(format!("TTS PCM 须非空偶数长度（实际 {}B）", pcm.len()));
    }
    Ok(pcm)
}

fn rr3_boost_pcm(pcm: &[u8]) -> Vec<u8> {
    pcm.chunks_exact(2)
        .flat_map(|c| {
            let s = i16::from_le_bytes([c[0], c[1]]) as i32;
            let g = s
                .saturating_mul(RR3_ASR_GAIN)
                .clamp(i16::MIN as i32, i16::MAX as i32);
            (g as i16).to_le_bytes()
        })
        .collect()
}

fn rr3_boundary() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("----rr3gw{:x}{:x}", t, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boost_and_pcm_rules() {
        let src = [0x00u8, 0x10, 0xff, 0x7f, 0xff, 0x7f];
        let got = rr3_boost_pcm(&src);
        assert_eq!(got.len(), 6);
        assert_eq!(i16::from_le_bytes([got[0], got[1]]), 0x4000);
        assert_eq!(i16::from_le_bytes([got[2], got[3]]), i16::MAX);
        assert!(rr3_pcm_ok(vec![1, 2]).is_ok());
        assert!(rr3_pcm_ok(vec![1]).is_err());
        assert!(rr3_pcm_ok(vec![]).is_err());
        let b1 = rr3_boundary();
        let b2 = rr3_boundary();
        assert!(b1.starts_with("----rr3gw") && b1 != b2);
    }

    #[test]
    fn redirect_not_followed() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        });
        let mut tr = Rr3Ureq {
            url: format!("http://{addr}/"),
            ctype: "application/json".into(),
            key: "sk-test".into(),
            cap: 64,
        };
        let req = Rr3CloudReq {
            interface: "测试".into(),
            body: b"{}".to_vec(),
            timeout_ms: 1_000,
            attempt: 1,
        };
        let resp = tr.rr3_send(&req).unwrap();
        assert_eq!(resp.status, 302);
        handle.join().unwrap();
    }
}
