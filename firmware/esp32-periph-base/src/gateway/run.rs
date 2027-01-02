// SPDX-License-Identifier: Apache-2.0
//! 网关常驻会话线程：连接/重连退避、Hello/Ready 握手、上行队列排空、心跳、
//! 回传 PCM 播放、Action 动作落地与 TurnEnd 收尾。
//!
//! 隔离纪律：会话内任何 I/O/协议错误都只结束本条会话（清 Ready、清上行队列、
//! 中止回传流），由外层按退避重连；不 panic、不在半坏连接上继续收发。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rr_gateway_proto::{rr3_gw_audio_pcm, rr3_gw_decode, rr3_gw_encode, rr3_gw_text, Rr3GwType};

use super::cfg::{rr3_gw_cfg_get, Rr3GwCfg, Rr3GwMode};
use super::link::{rr3_gw_connect, Rr3WsCli, Rr3WsPoll};
use super::say::Rr3GwSay;
use super::{
    rr3_gw_state, rr3_gw_up_clear, rr3_gw_up_pop, GW_EPOCH, GW_LIVE, GW_RX, GW_TURNS, GW_TX,
};
use crate::log::{rr3_info, rr3_warn};
use crate::servo::Axis;
use crate::state::{lock_bus, now_ms, push_job, rr3_expr_set, rr3_expr_temp, Bus, Job};

/// 应用层心跳间隔与静默判死窗（3 个心跳周期无任何响应即断线重连）。
const RR3_GW_PING_MS: u64 = 5_000;
const RR3_GW_SILENCE_MS: u64 = 15_000;
/// 重连退避（指数封顶 10s）。
const RR3_GW_BACKOFF_MIN: u64 = 1_000;
const RR3_GW_BACKOFF_MAX: u64 = 10_000;

/// 网关线程只起一次；配置写入后由 HTTP 写口触发启动。
static GW_STARTED: AtomicBool = AtomicBool::new(false);

/// 起网关常驻线程（失败点名不 panic；栈预算取矩阵投影常量）。
/// 仅在配置已指向网关时落栈：未配置的 classic 不在启动期白占 16 KB 栈预算。
pub(crate) fn rr3_gw_start(bus: &Arc<Mutex<Bus>>) {
    let cfg = rr3_gw_cfg_get();
    if rr3_gw_act(&cfg).is_some() || GW_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let need = crate::res_gen::RR3_ST_GATEWAY + 4_096;
    let largest = crate::mem::rr3_heap_wait(need, 1_500);
    if largest < need {
        rr3_info(
            "gw",
            &format!("起栈前连续堆不足 largest={largest}B < {need}B，仍尝试"),
        );
    }
    let bus = Arc::clone(bus);
    let sp = thread::Builder::new()
        .name("rr3-gw".into())
        .stack_size(crate::res_gen::RR3_ST_GATEWAY)
        .spawn(move || rr3_gw_loop(bus));
    if let Err(e) = sp {
        GW_STARTED.store(false, Ordering::Release);
        crate::degrade::rr3_mark("gateway", format!("起网关线程失败: {e:?}"));
    }
}

/// 配置态判定：None=应连接；Some(state)=停在空闲态（local/unconfigured）。
fn rr3_gw_act(cfg: &Rr3GwCfg) -> Option<&'static str> {
    if cfg.mode != Rr3GwMode::Gateway {
        return Some("local");
    }
    if cfg.host.is_empty() {
        return Some("unconfigured");
    }
    None
}

fn rr3_gw_loop(bus: Arc<Mutex<Bus>>) {
    let mut backoff = RR3_GW_BACKOFF_MIN;
    loop {
        let cfg = rr3_gw_cfg_get();
        if let Some(st) = rr3_gw_act(&cfg) {
            GW_LIVE.store(false, Ordering::Release);
            rr3_gw_state(st, "");
            thread::sleep(Duration::from_millis(500));
            continue;
        }
        rr3_gw_state("connecting", "");
        let epoch = GW_EPOCH.load(Ordering::Acquire);
        let rc = rr3_gw_open(&cfg).and_then(|cli| {
            let now = now_ms();
            let mut s = Rr3GwSess {
                cli,
                bus: Arc::clone(&bus),
                epoch,
                last_rx: now,
                last_ping: now,
                ping_seq: 0,
                say: Rr3GwSay::default(),
            };
            let rc = s.rr3_run();
            s.say.rr3_abort();
            rc
        });
        GW_LIVE.store(false, Ordering::Release);
        let dropped = rr3_gw_up_clear();
        if dropped > 0 {
            rr3_info("gw", &format!("会话结束清上行队列 {dropped} 帧"));
        }
        if let Err(e) = rc {
            rr3_gw_state("backoff", &e);
            thread::sleep(Duration::from_millis(backoff));
            backoff = (backoff * 2).min(RR3_GW_BACKOFF_MAX);
            continue;
        }
        backoff = RR3_GW_BACKOFF_MIN;
        thread::sleep(Duration::from_millis(200));
    }
}

/// 建链 + 发 Hello 首帧（网关要求首帧 Hello，见 rr3-gateway session::rr3_frame）。
fn rr3_gw_open(cfg: &Rr3GwCfg) -> Result<Rr3WsCli, String> {
    let mut cli = rr3_gw_connect(&cfg.host, cfg.port)?;
    let mut hv = serde_json::json!({"proto": 1, "dev": "esp32-classic"});
    if !cfg.token.is_empty() {
        hv["token"] = serde_json::json!(cfg.token);
    }
    let hello = hv.to_string();
    let mut buf = [0u8; 256];
    let Ok(n) = rr3_gw_encode(Rr3GwType::Hello, 0, hello.as_bytes(), &mut buf) else {
        return Err("Hello 编码失败（缓冲不足）".to_string());
    };
    cli.rr3_ws_send(0x2, &buf[..n])?;
    GW_TX.fetch_add(1, Ordering::Relaxed);
    rr3_info(
        "gw",
        &format!(
            "TCP/WS 已连 {}:{}，Hello 已发（token_set={}）",
            cfg.host,
            cfg.port,
            !cfg.token.is_empty()
        ),
    );
    Ok(cli)
}

struct Rr3GwSess {
    cli: Rr3WsCli,
    bus: Arc<Mutex<Bus>>,
    epoch: u32,
    last_rx: u64,
    last_ping: u64,
    ping_seq: u16,
    say: Rr3GwSay,
}

impl Rr3GwSess {
    fn rr3_run(&mut self) -> Result<(), String> {
        loop {
            if GW_EPOCH.load(Ordering::Acquire) != self.epoch {
                rr3_info("gw", "配置已变更，关闭旧连接重连");
                return Ok(());
            }
            self.rr3_step()?;
        }
    }

    fn rr3_step(&mut self) -> Result<(), String> {
        self.rr3_drain()?;
        if let Rr3WsPoll::Bin(raw) = self.cli.rr3_ws_poll()? {
            self.rr3_on_bin(&raw);
        }
        let now = now_ms();
        if now.saturating_sub(self.last_rx) > RR3_GW_SILENCE_MS {
            return Err(format!("网关 {RR3_GW_SILENCE_MS}ms 无响应（心跳超时）"));
        }
        if now.saturating_sub(self.last_ping) >= RR3_GW_PING_MS {
            self.rr3_ping()?;
        }
        Ok(())
    }

    /// 排空语音线程产出的上行应用帧（按序写 WS 二进制帧）。
    fn rr3_drain(&mut self) -> Result<(), String> {
        while let Some(app) = rr3_gw_up_pop() {
            self.cli.rr3_ws_send(0x2, &app)?;
            GW_TX.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    fn rr3_ping(&mut self) -> Result<(), String> {
        self.ping_seq = self.ping_seq.wrapping_add(1);
        let mut buf = [0u8; 16];
        let Ok(n) = rr3_gw_encode(Rr3GwType::Ping, self.ping_seq, b"hb", &mut buf) else {
            return Err("Ping 编码失败".to_string());
        };
        self.cli.rr3_ws_send(0x2, &buf[..n])?;
        GW_TX.fetch_add(1, Ordering::Relaxed);
        self.last_ping = now_ms();
        Ok(())
    }

    fn rr3_on_bin(&mut self, raw: &[u8]) {
        self.last_rx = now_ms();
        GW_RX.fetch_add(1, Ordering::Relaxed);
        let Ok(frame) = rr3_gw_decode(raw) else {
            rr3_warn("gw", &format!("应用帧解码失败（{}B）", raw.len()));
            return;
        };
        if let Err(e) = self.rr3_frame_kind(frame) {
            rr3_warn("gw", &format!("帧处理失败 kind={:?}: {e}", frame.kind));
        }
    }

    fn rr3_frame_kind(&mut self, frame: rr_gateway_proto::Rr3GwFrame<'_>) -> Result<(), String> {
        if frame.kind == Rr3GwType::Ready {
            GW_LIVE.store(true, Ordering::Release);
            rr3_gw_state("ready", "");
            rr3_info(
                "gw",
                &format!(
                    "Ready 就绪（{}）",
                    rr3_gw_text(frame.payload).unwrap_or("{}")
                ),
            );
            return Ok(());
        }
        if frame.kind == Rr3GwType::Action {
            if let Err(e) = rr3_gw_action(&self.bus, frame.payload) {
                rr3_info("gw", &format!("Action 忽略: {e}"));
            }
            return Ok(());
        }
        if frame.kind == Rr3GwType::AudioDown {
            let pcm = rr3_gw_audio_pcm(&frame).map_err(|e| e.rr3_as_str().to_string())?;
            self.say.rr3_push(&self.bus, pcm);
            return Ok(());
        }
        if frame.kind == Rr3GwType::TurnEnd {
            self.say.rr3_finish();
            GW_TURNS.fetch_add(1, Ordering::Relaxed);
            rr3_expr_set(&self.bus, "idle");
            rr3_info(
                "gw",
                &format!("轮次结束（{}）", rr3_gw_text(frame.payload).unwrap_or("{}")),
            );
            return Ok(());
        }
        self.rr3_ctrl(frame.seq, frame.kind, frame.payload)
    }

    fn rr3_ctrl(&mut self, seq: u16, kind: Rr3GwType, payload: &[u8]) -> Result<(), String> {
        if kind == Rr3GwType::Error {
            rr3_info(
                "gw",
                &format!("网关 Error: {}", rr3_gw_text(payload).unwrap_or("?")),
            );
            self.say.rr3_abort();
            rr3_expr_temp(&self.bus, "confused", 2_500);
            return Ok(());
        }
        if kind == Rr3GwType::Ping {
            let mut buf = [0u8; 128];
            let data = payload.get(..payload.len().min(64)).unwrap_or(payload);
            let n = rr3_gw_encode(Rr3GwType::Pong, seq, data, &mut buf)
                .map_err(|e| format!("Pong 编码失败: {}", e.rr3_as_str()))?;
            self.cli.rr3_ws_send(0x2, &buf[..n])?;
            GW_TX.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        if kind == Rr3GwType::Pong {
            return Ok(());
        }
        rr3_info("gw", &format!("忽略非预期帧 kind={kind:?}"));
        Ok(())
    }
}

/// Action 业务落地：servo → pan 逻辑角转 raw 入队；relay 无硬件显式点名忽略。
fn rr3_gw_action(bus: &Arc<Mutex<Bus>>, payload: &[u8]) -> Result<(), String> {
    let Ok(text) = rr3_gw_text(payload) else {
        return Err("Action 负载非 UTF-8".to_string());
    };
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("Action JSON 非法: {e}"))?;
    let Some(kind) = v.get("kind").and_then(|x| x.as_str()) else {
        return Err("Action 缺 kind".to_string());
    };
    if kind == "relay" {
        let Some(on) = v.get("on").and_then(|x| x.as_bool()) else {
            return Err("relay 缺 on".to_string());
        };
        rr3_info(
            "gw",
            &format!("动作 relay on={on}（本板无继电器，忽略执行）"),
        );
        return Ok(());
    }
    if kind != "servo" {
        return Err(format!("未知 Action kind={kind}"));
    }
    let Some(x) = v.get("angle_deg") else {
        return Err("servo 缺 angle_deg".to_string());
    };
    let Some(deg) = x
        .as_i64()
        .or_else(|| x.as_u64().and_then(|u| i64::try_from(u).ok()))
    else {
        return Err("servo angle_deg 非整数".to_string());
    };
    let Ok(ui) = i32::try_from(deg) else {
        return Err("servo 角度越界（pan 60..=120）".to_string());
    };
    let Ok(raw) = crate::board::ui_to_raw(Axis::Pan, ui) else {
        return Err("servo 角度越界（pan 60..=120）".to_string());
    };
    lock_bus(bus).st.wander_on = false;
    push_job(
        bus,
        Job::Move {
            pan: Some(raw),
            tilt: None,
        },
    );
    rr3_info("gw", &format!("动作 servo angle_deg={ui} → pan raw={raw}"));
    Ok(())
}
