// SPDX-License-Identifier: Apache-2.0
//! 运动命令面（PAN/TILT/SERVO/SCAN/WANDER 与角度参数解析）：只置位并排队作业，
//! 不阻塞控制线程；``SCAN/WANDER`` 的串行与随机起摆语义随注释原样迁入。

use std::sync::{Arc, Mutex};

use crate::board::{raw_to_ui, ui_to_raw};
use crate::servo::Axis;
use crate::state::{esp_random_u32, lock_bus, push_job, Bus, Job};

type Rr3MotionFn = for<'a, 'b> fn(
    &mut std::str::SplitWhitespace<'a>,
    &'b Arc<Mutex<Bus>>,
) -> Result<String, String>;

const RR3_MOTION_CMDS: [(&str, Rr3MotionFn); 5] = [
    ("PAN", cmd_pan),
    ("TILT", cmd_tilt),
    ("SERVO", cmd_servo),
    ("SCAN", cmd_scan),
    ("WANDER", cmd_wander),
];

pub(super) fn rr3_cmd_motion(
    head: &str,
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Option<Result<String, String>> {
    let (_, f) = RR3_MOTION_CMDS.iter().find(|(k, _)| *k == head)?;
    Some(f(parts, bus))
}

/// 外部点名让位：写死动作命令一到，自主扫摆必须停（否则动作被自主节拍打断）。
fn claim_motion(bus: &Arc<Mutex<Bus>>) {
    lock_bus(bus).st.wander_on = false;
}

/// `PAN <deg>`：单轴移动。**不写前记账**——`st` 角度只由运行面在作业成功后镜像
/// 硬件真值（见 runtime `exec_job`），失败/排队时读接口不复述没到达的角。
fn cmd_pan(
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Result<String, String> {
    let ui = parse_deg(parts.next())?;
    let raw = ui_to_raw(Axis::Pan, ui)?;
    claim_motion(bus);
    push_job(
        bus,
        Job::Move {
            pan: Some(raw),
            tilt: None,
        },
    );
    push_job(bus, Job::RedrawOled);
    Ok(format!("OK pan={ui}"))
}

/// `TILT <deg>`：单轴移动，记账口径同 `PAN`。
fn cmd_tilt(
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Result<String, String> {
    let ui = parse_deg(parts.next())?;
    let raw = ui_to_raw(Axis::Tilt, ui)?;
    claim_motion(bus);
    push_job(
        bus,
        Job::Move {
            pan: None,
            tilt: Some(raw),
        },
    );
    push_job(bus, Job::RedrawOled);
    Ok(format!("OK tilt={ui}"))
}

/// `SERVO <pan> <tilt>`：串行降级（运行面先 pan 到位 → 整定 → 再 tilt，削峰值
/// 电流），两轴角度由运行面在整条串行移动成功后提交。任一角非法即整条拒发。
fn cmd_servo(
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Result<String, String> {
    let (ui_p, ui_t) = parse_pair(parts)?;
    let p = ui_to_raw(Axis::Pan, ui_p)?;
    let t = ui_to_raw(Axis::Tilt, ui_t)?;
    claim_motion(bus);
    push_job(
        bus,
        Job::Move {
            pan: Some(p),
            tilt: Some(t),
        },
    );
    push_job(bus, Job::RedrawOled);
    Ok(format!("OK pan={ui_p} tilt={ui_t}"))
}

/// 取两个逻辑角度参数：任一缺失/非数都归为同一条参数文案。
fn parse_pair(parts: &mut std::str::SplitWhitespace<'_>) -> Result<(i32, i32), String> {
    match (parse_deg(parts.next()), parse_deg(parts.next())) {
        (Ok(p), Ok(t)) => Ok((p, t)),
        _ => {
            let (pl, ph) = crate::board::ui_range(Axis::Pan);
            let (tl, th) = crate::board::ui_range(Axis::Tilt);
            Err(format!(
                "SERVO 需两个角度参数（pan {pl}~{ph}，tilt {tl}~{th}）"
            ))
        }
    }
}

/// `SCAN`：判据②（**串行**）——运行面按本轴行程五等分点逐点扫描（点位由
/// `axis_scan_points` 从轴档案行程生成，不写副本），每点先 pan 到位再 tilt 到位，逐点
/// outbox 回包。控制面只置位 + 排队并即刻 ack——不被 ~6s 的扫描阻塞（旧版在
/// 命令线程里跑，是"卡顿"来源之一）。
fn cmd_scan(
    _parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Result<String, String> {
    claim_motion(bus); // 判据测试不被自主扫摆扰动
    push_job(bus, Job::Scan);
    Ok("OK scan queued (串行 pan→tilt，逐点回包)".into())
}

/// `WANDER [STOP]`：无参开自主扫摆（两轴方向独立随机），`STOP` 停摆并回报当前角。
fn cmd_wander(
    parts: &mut std::str::SplitWhitespace<'_>,
    bus: &Arc<Mutex<Bus>>,
) -> Result<String, String> {
    match parts.next() {
        Some("STOP") => {
            claim_motion(bus);
            let (p, t) = {
                let b = lock_bus(bus);
                (
                    raw_to_ui(Axis::Pan, b.st.pan_deg),
                    raw_to_ui(Axis::Tilt, b.st.tilt_deg),
                )
            };
            Ok(format!("OK wander off pan={p} tilt={t}"))
        }
        None => {
            {
                let mut b = lock_bus(bus);
                b.st.wander_on = true;
                // 两轴方向独立随机起步，立即起摆
                b.st.wander_pan_dir = if esp_random_u32() % 2 == 0 { 1 } else { -1 };
                b.st.wander_tilt_dir = if esp_random_u32() % 2 == 0 { 1 } else { -1 };
                b.st.next_wander_ms = 0;
            }
            let (p, t) = {
                let b = lock_bus(bus);
                (
                    raw_to_ui(Axis::Pan, b.st.pan_deg),
                    raw_to_ui(Axis::Tilt, b.st.tilt_deg),
                )
            };
            Ok(format!("OK wander on pan={p} tilt={t}"))
        }
        Some(other) => Err(format!("WANDER 参数非法: {other}（无参=开，STOP=停）")),
    }
}
/// 逻辑角参数解析（pan 60-120；tilt -25~25，0=垂直、负抬头正低头；越界由 `ui_to_raw` fail-closed）。
fn parse_deg(s: Option<&str>) -> Result<i32, String> {
    let Some(s) = s else {
        return Err("缺角度参数".into());
    };
    s.parse().map_err(|_| format!("角度参数非法: \"{s}\""))
}
