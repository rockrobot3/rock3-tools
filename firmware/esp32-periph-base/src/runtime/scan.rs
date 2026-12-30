// SPDX-License-Identifier: Apache-2.0
//! 轨道采样与全轨扫描（批908 自 `runtime.rs` 拆出）：`job_rail`/`sample_rail`
//! 采 5V 轨并喂判定核，`rt_scan`/`rt_scan_point` 按本轴行程五等分点串行扫描
//! 并回读回包。作业分派与动作/节拍面留父册，本册只编排采样与扫描。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::autonomy::rr3_beat_rt;
use crate::board::{DUTY_MAX, DUTY_MIN, SCAN_POINT_MS};
use crate::periph::RtPeriph;
use crate::power::{rr3_rail_raw_valid, RailTier};
use crate::servo::{axis_scan_points, duty_to_deg, Axis};
use crate::state::{lock_bus, outbox_push, Bus};

use super::rr3_note;

/// 5V 轨单次采样（`SampleRail` 臂）：成功按有效/悬空两态回包，读失败回 ERR。
pub(super) fn job_rail(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) {
    match sample_rail(ph, bus) {
        Ok((mv, raw)) => {
            ph.rail_log.reset();
            let valid = { lock_bus(bus).st.rail_valid };
            if valid {
                println!("[periph] RAIL 采样 rail={mv}mV pin_raw={raw}");
                outbox_push(bus, format!("RAIL rail={mv}mV raw={raw}"));
            } else {
                println!("[periph] RAIL 采样: ADC 悬空/饱和 raw={raw}");
                outbox_push(
                    bus,
                    format!("ERR RAIL ADC 悬空/饱和 raw={raw}（检查 2:1 分压）"),
                );
            }
        }
        Err(e) => {
            rr3_note(&mut ph.rail_log, "RAIL 采样失败", &e);
            outbox_push(bus, format!("ERR RAIL 采样失败: {e}"));
        }
    }
}

/// 采样一次 5V 轨 → 判欠压档 → 写共享状态（**机制面**，方案A Q1/Q2）：有效采样
/// 才更新 `st.rail_valid/rail_mv/rail_raw/rail_tier`（越阈事件另计
/// `st.rail_low_events` 并打站）；ADC 悬空/饱和（raw 0/4090..=4095）只记
/// `rail_valid=false` 并回 absent，不喂判定核；ADC 读失败仍只回 Err（不改状态）。
/// 判定核 [`crate::power::RailJudge`] 在此喂一拍：边沿产**一次性越阈事件**
/// （打站/计数），电平产**档位**（驱动面拒动/降级）。
pub(super) fn sample_rail(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) -> Result<(u16, u16), String> {
    let (mv, raw) = ph.rail_sample()?;
    if !rr3_rail_raw_valid(raw) {
        // 武装态下 ADC 悬空/饱和视为测点失效：fail-closed 落到 severe 拒动档，
        // 不沿用旧档位放行舵机（未武装仍只观测，维持原口径）。
        if ph.rail_gate_armed() {
            ph.rail_tier = RailTier::Severe;
        }
        let mut b = lock_bus(bus);
        b.st.rail_valid = false;
        b.st.rail_mv = 0;
        b.st.rail_raw = raw;
        return Ok((0, raw));
    }
    let prev_tier = ph.rail_tier;
    let (tier, event) = ph.rail_judge.feed(mv);
    ph.rail_tier = tier;
    {
        let mut b = lock_bus(bus);
        b.st.rail_valid = true;
        b.st.rail_mv = mv;
        b.st.rail_raw = raw;
        b.st.rail_tier = tier;
        if event {
            b.st.rail_low_events = b.st.rail_low_events.saturating_add(1);
        }
    }
    if event && (ph.rail_gate_armed() || prev_tier != tier) {
        // 未接闸时把"只观测、不拒动"写在同一行：无标定表/表坏时 ADC 浮空或占位阈值
        // 会读出伪欠压，运维看到 severe 不该去追一个不存在的电源故障；同档抖动只在
        // 档位变化时打一行，避免伪欠压反复刷日志。
        let gate = if ph.rail_gate_armed() {
            ""
        } else {
            "（未接闸：无合法标定表，仅观测不拒动）"
        };
        println!(
            "[periph] 5V 轨欠压越阈 tier={} rail={mv}mV raw={raw}{gate}",
            tier.name()
        );
    }
    Ok((mv, raw))
}

/// SCAN 判据②（运行面执行）：两轴各按本轴行程五等分点**串行**扫描——每点先 pan
/// 到位、驻留，再 tilt 到位、驻留（任一时刻只驱动一轴），逐点 LEDC 寄存器回读
/// 换算并 outbox 回包。旧版两轴并行 + 写死 0/45/135/180 越程，正是堵转来源。
pub(super) fn rt_scan(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) {
    let pan_pts = axis_scan_points(Axis::Pan);
    let tilt_pts = axis_scan_points(Axis::Tilt);
    let mut ok = true;
    for (i, (dp, dt)) in pan_pts.iter().zip(tilt_pts.iter()).enumerate() {
        if !rt_scan_point(ph, bus, i, *dp, *dt) {
            ok = false;
            break;
        }
    }
    outbox_push(
        bus,
        if ok {
            "OK scan done".into()
        } else {
            "ERR SCAN 中途失败（见 monitor 日志）".into()
        },
    );
}

/// 单点扫描：pan→驻留→tilt→驻留→回读→记账回包；任一步失败打点并中止整轮。
fn rt_scan_point(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>, i: usize, dp: u32, dt: u32) -> bool {
    let p = match ph.servo_set(Axis::Pan, dp) {
        Ok(p) => p,
        Err(e) => {
            rr3_note(&mut ph.servo_log, "SCAN pan 失败", &e);
            return false;
        }
    };
    thread::sleep(Duration::from_millis(SCAN_POINT_MS));
    let t = match ph.servo_set(Axis::Tilt, dt) {
        Ok(t) => t,
        Err(e) => {
            rr3_note(&mut ph.servo_log, "SCAN tilt 失败", &e);
            return false;
        }
    };
    thread::sleep(Duration::from_millis(SCAN_POINT_MS));
    // 整轮扫描 ≈12 s，高于 motion/ui 的 4 s 超时窗——每个点是一次真实进度，
    // 在此续命（心跳语义 = 线程仍在推进，不是"结果已产出"）。
    rr3_beat_rt();
    // 回读闭环：LEDC 寄存器实际 duty 换算回角度（duty_to_deg），与设定角并打
    // ——判据②"目视 + 串口回读一致"的硬件侧证据
    let (pr, tr) = (
        duty_to_deg(ph.pan.get_duty(), DUTY_MIN, DUTY_MAX),
        duty_to_deg(ph.tilt.get_duty(), DUTY_MIN, DUTY_MAX),
    );
    {
        let mut b = lock_bus(bus);
        b.st.wander_on = false;
        b.st.pan_deg = p;
        b.st.tilt_deg = t;
    }
    println!(
        "[periph] SCAN point={} pan={}(read {pr}) tilt={}(read {tr})",
        i + 1,
        p,
        t
    );
    outbox_push(
        bus,
        format!("SCAN point={} pan={p} read={pr} tilt={t} read={tr}", i + 1),
    );
    true
}
