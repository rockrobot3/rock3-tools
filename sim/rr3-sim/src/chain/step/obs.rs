// SPDX-License-Identifier: Apache-2.0
//! 总线观察者（自 `step.rs` 抽出，判据不变）：裸 UDS + rr3.register 最小身份，
//! 订阅 vad_start / servo/state 两路一次性广播；取证袋、超时点名与"取证后排空"
//! 归本文件，起进程与日志巡检在 `step`。

use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rr_bus::RR3_TASK_RRD;
use rr_ipc::{
    opcode, rr3_body_encode, rr3_body_split, rr3_frame_read, rr3_frame_write, Rr3Frame,
    Rr3FrameError, Rr3Header, Rr3PayloadType,
};
use serde_json::{json, Value};

use crate::chain::{Rr3ChainFix, RR3_ACT_TOPIC_SERVO_STATE, RR3_CHAIN_OBS, RR3_SENSE_TOPIC_VAD};

/// 观察者取证袋：判向档（deg/bin）与转向落角。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Rr3ChainObs {
    pub doa_deg: Option<i64>,
    pub doa_bin: Option<String>,
    pub servo_angle: Option<i64>,
}

impl Rr3ChainObs {
    /// 两路取证齐了（收集循环的停机条件）
    pub fn rr3_obs_ready(&self) -> bool {
        self.doa_deg.is_some() && self.servo_angle.is_some()
    }
}

/// 事件体喂进取证袋（纯函数，tests 直测）：vad_start 携 doa 取判向档
/// （offset 不带 doa，批F2 负载纪律，喂了也取不到），servo/state 取落角。
pub fn rr3_obs_feed(obs: &mut Rr3ChainObs, body: &Value) {
    match body.get("topic").and_then(Value::as_str) {
        Some(RR3_SENSE_TOPIC_VAD) => rr3_obs_doa(obs, body),
        Some(RR3_ACT_TOPIC_SERVO_STATE) => {
            obs.servo_angle = body.get("angle_deg").and_then(Value::as_i64);
        }
        _ => {}
    }
}

/// vad_start 的 doa 档入袋（offset 不带 doa，喂了也取不到）。
fn rr3_obs_doa(obs: &mut Rr3ChainObs, body: &Value) {
    if let Some(d) = body.get("doa") {
        obs.doa_deg = d.get("deg").and_then(Value::as_i64);
        obs.doa_bin = d.get("bin").and_then(Value::as_str).map(str::to_string);
    }
}

/// 裸 UDS 观察者：rr3.register 最小身份（与 e2e support 的 rr3_connect_observer
/// 同一机制）。应答 id=1 的 error 面原样带回（注册被拒要当场可辨，不等取证超时）。
fn rr3_obs_register(stream: &mut UnixStream, manifest_text: &str) -> Result<(), String> {
    // 读超时先行：注册应答不来时按 deadline 收口，不无限阻塞演练
    rr3_obs_arm(stream, Duration::from_secs(2))?;
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "rr3.register",
        "params": {"name": RR3_CHAIN_OBS, "manifest": manifest_text}
    });
    rr3_frame_write(stream, &rr3_obs_frame(Rr3PayloadType::Request, &body))
        .map_err(|e| format!("写注册帧失败: {e:?}"))?;
    rr3_obs_wait(stream)
}

/// 等注册应答：2s 一拍读，10s deadline 统一收口。
fn rr3_obs_wait(stream: &mut UnixStream) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() <= deadline {
        if rr3_obs_one(stream)? {
            return Ok(());
        }
    }
    Err("注册应答超时（10s）：rrd 没应答 rr3.register".to_string())
}

/// 一拍：读到注册成功应答回 `true`；读超时/不入账回 `false` 继续等；
/// 对端关闭（rrd 退出）立即报错，不得空转到 deadline。
fn rr3_obs_one(stream: &mut UnixStream) -> Result<bool, String> {
    match rr3_frame_read(&mut *stream) {
        Ok(frame) => rr3_obs_reply(&frame.payload).map(|hit| hit.is_some()),
        Err(Rr3FrameError::Closed) => Err("观察者注册前连接已关闭（rrd 退出？）".to_string()),
        // 读超时（2s 一拍）：到 deadline 统一收口
        Err(_) => Ok(false),
    }
}

/// 单帧归类：`Ok(Some(()))` = 注册成功，`Ok(None)` = 不入账继续等；
/// `Err` = JSON 非形或注册被拒（原样带回原因）。
fn rr3_obs_reply(payload: &[u8]) -> Result<Option<()>, String> {
    let Some(v) = rr3_obs_reply_body(payload)? else {
        return Ok(None);
    };
    if v.get("error").is_some_and(Value::is_object) {
        return Err(format!("观察者注册被拒: {}", v["error"]));
    }
    Ok(Some(()))
}

/// 注册应答体：非 Response、id≠1、非 JSON 都不入账（`Ok(None)`）；非 JSON 是错。
fn rr3_obs_reply_body(payload: &[u8]) -> Result<Option<Value>, String> {
    let Ok((ty, raw)) = rr3_body_split(payload) else {
        return Ok(None);
    };
    rr3_obs_response(ty, &raw)
}

/// Response 帧体：非 Response/id≠1 不入账，非 JSON 是错。
fn rr3_obs_response(ty: Rr3PayloadType, raw: &[u8]) -> Result<Option<Value>, String> {
    if ty != Rr3PayloadType::Response {
        return Ok(None); // 注册期间到达的广播/通知不入账
    }
    let v: Value = serde_json::from_slice(raw).map_err(|e| format!("注册应答非 JSON: {e}"))?;
    Ok(rr3_obs_id_ok(&v).then_some(v))
}

/// 注册应答的 id 门（id≠1 不入账）。
fn rr3_obs_id_ok(v: &Value) -> bool {
    v.get("id").and_then(Value::as_u64) == Some(1)
}

/// 取证收集：从读泵通道取事件直到两路证据齐或超时。读超时按"这拍没帧"继续，
/// 到 deadline 收口——缺什么在错误里点名什么。
pub(crate) fn rr3_obs_collect(
    link: &mut Rr3ObsLink,
    deadline: Duration,
) -> Result<Rr3ChainObs, String> {
    let mut obs = Rr3ChainObs::default();
    let t0 = Instant::now();
    while !obs.rr3_obs_ready() {
        rr3_obs_deadline(t0, deadline, &obs)?;
        rr3_obs_take(link, &mut obs)?;
    }
    Ok(obs)
}

/// 一拍取证：250ms 内来帧就喂袋，超时按"这拍没帧"继续（deadline 统一收口）；
/// 读泵退场（rrd 断链）立即报错，不得无等待热转到 deadline。
fn rr3_obs_take(link: &mut Rr3ObsLink, obs: &mut Rr3ChainObs) -> Result<(), String> {
    match link.rx.recv_timeout(Duration::from_millis(250)) {
        Ok(v) => {
            rr3_obs_feed(obs, &v);
            Ok(())
        }
        Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err("观察者读泵已退场（rrd 断链，取证无法继续）".to_string())
        }
    }
}

/// 读超时设置（注册应答 2s 一拍；读泵沿用同一超时轮询连接存活）。
fn rr3_obs_arm(stream: &mut UnixStream, timeout: Duration) -> Result<(), String> {
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| format!("设读超时失败: {e}"))
}

/// 取证超时门（缺什么在错误里点名什么）。
fn rr3_obs_deadline(t0: Instant, deadline: Duration, obs: &Rr3ChainObs) -> Result<(), String> {
    if t0.elapsed() >= deadline {
        return Err(format!(
            "超时（{deadline:?}）：全链取证未齐（doa={:?} servo={:?}）——判向注入或意图-转向链没走通",
            obs.doa_deg, obs.servo_angle
        ));
    }
    Ok(())
}

/// 观察者连接：注册成功即起读泵（持续排空，Event 体经通道交给收集器）。收集端
/// 250ms 一拍追不上广播时，读泵仍在消费——rrd 不会把观察者当慢订阅者丢帧
/// （结构迁移后 fanout 上界 128 帧，取证窗口内 pcm 广播就会顶满它）。
pub(crate) struct Rr3ObsLink {
    rx: mpsc::Receiver<Value>,
}

/// 观察者上行帧（src=0 注册前约定，dst=rrd；与 sim_peer 的本地 rr3_send 同形）
fn rr3_obs_frame(ty: Rr3PayloadType, body: &Value) -> Rr3Frame {
    let payload = rr3_body_encode(ty, body.to_string().as_bytes());
    Rr3Frame {
        header: Rr3Header {
            opcode: opcode::SEND,
            flags: 0,
            trace_id: 0,
            timestamp_ns: 0,
            src_task: 0,
            dst_task: RR3_TASK_RRD,
            payload_len: payload.len() as u32,
            payload_crc32: rr_ipc::rr3_crc32(&payload),
        },
        payload,
    }
}

/// 观察者连总线并注册（最小身份，专收两个取证主题）。
pub(crate) fn rr3_chain_obs_up(
    fix: &Rr3ChainFix,
    report: &mut String,
) -> Result<Rr3ObsLink, String> {
    let mut obs_stream = UnixStream::connect(&fix.socket)
        .map_err(|e| format!("观察者连 {:?} 失败: {e}", fix.socket))?;
    let obs_manifest_text = std::fs::read_to_string(&fix.obs_manifest)
        .map_err(|e| format!("读 {:?} 失败: {e}", fix.obs_manifest))?;
    rr3_obs_register(&mut obs_stream, &obs_manifest_text)?;
    report.push_str(&format!(
        "总线观察者已注册（{RR3_CHAIN_OBS}，订阅 {RR3_SENSE_TOPIC_VAD} / {RR3_ACT_TOPIC_SERVO_STATE}）\n"
    ));
    Ok(rr3_obs_pump(obs_stream))
}

/// 读泵：注册后立即持续读帧，Event 体经无界通道交给收集器；接收端消失（取证
/// 结束）后继续读并丢弃——它不参与判据，职责只是"观察者自己别把队列读满"。
fn rr3_obs_pump(mut stream: UnixStream) -> Rr3ObsLink {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || loop {
        match rr3_frame_read(&mut stream) {
            Ok(frame) => {
                let Some(v) = rr3_obs_event(&frame) else {
                    continue;
                };
                let _ = tx.send(v);
            }
            // 2s 读超时是常态（无帧可读）：小睡再读，别热转；对端关闭即收工。
            Err(Rr3FrameError::Closed) => return,
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    });
    Rr3ObsLink { rx }
}

/// 帧 → 事件体（非 Event/坏体回 None，读泵只转发可判读的事件）。
fn rr3_obs_event(frame: &Rr3Frame) -> Option<Value> {
    let Ok((ty, raw)) = rr3_body_split(&frame.payload) else {
        return None;
    };
    if ty != Rr3PayloadType::Event {
        return None;
    }
    serde_json::from_slice(&raw).ok()
}

/// 取证后收掉收集端：读泵继续排空（接收端已消失，Event 直接丢弃），
/// 观察者连接不会在 rrd 侧积压（续轮二十七实证的假故障面）。
pub(crate) fn rr3_obs_drain(link: Rr3ObsLink) {
    drop(link);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 读泵退场：收集端须立刻点名失败，不得无等待热转到 60s deadline。
    #[test]
    fn obs_collect_fails_fast_on_pump_exit() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let mut link = Rr3ObsLink { rx };
        let e = rr3_obs_collect(&mut link, Duration::from_secs(30)).unwrap_err();
        assert!(e.contains("读泵"), "{e}");
    }

    /// 注册前对端关闭：立即点名关闭，不等 10s 超时。
    #[test]
    fn obs_register_closed_fails_fast() {
        let (mut a, b) = UnixStream::pair().unwrap();
        drop(b);
        rr3_obs_arm(&mut a, Duration::from_secs(2)).unwrap();
        let e = rr3_obs_one(&mut a).unwrap_err();
        assert!(e.contains("关闭"), "{e}");
    }
}
