// SPDX-License-Identifier: Apache-2.0
//! 运行期任务面：作业执行、轨道采样、舵机动作与自主节拍。
//!
//! `exec_job` 是帧分派落地的唯一执行入口；轨道采样与全轨扫描在 `scan` 子册
//! （`sample_rail`/`rt_scan`）；`rt_move`/`autonomous_tick` 是舵机与自主节拍策略。
//! 安全/限幅判据在 `board.rs` 与共享机制件，本文件只编排。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::autonomy::rr3_beat_rt;
use crate::board::{
    self, AXIS_SETTLE_MS, DUTY_MAX, DUTY_MIN, RAIL_SAMPLE_PERIOD_MS, RUNTIME_TICK_MS,
    SERVO_INDEPENDENT_POWER,
};
use crate::log::{rr3_info, rr3_warn};
use crate::periph::RtPeriph;
use crate::servo::{duty_to_deg, Axis};
use crate::state::{lock_bus, now_ms, outbox_push, Bus, Job};
use periph_mech::log_gate::Rr3LogCount;

mod scan;

/// 稳态错误的一拍（批685）：限流打点——前 3 次逐条、其后每 30 次一条摘要
/// （判据在 `periph_mech::log_gate`）。渲染/驱动动作照走，只压日志。
fn rr3_note(log: &mut Rr3LogCount, what: &str, e: &str) {
    if log.hit() {
        rr3_warn(
            "periph",
            &format!("{what}（连续第 {} 次）: {e}", log.seen()),
        );
    }
}

// ---------------------------------------------------------------------------
// 运行面（独占 I2C0 + LEDC）：执行硬件作业 + 自主节拍（表情微动作 / 云台扫摆）
// ---------------------------------------------------------------------------

/// 运行面主循环：有作业即取之执行（硬件慢动作全在此），无作业走自主节拍（10ms
/// 一拍）。**慢 I2C / 舵机整定都停在本线程**——控制面命令吞吐不受其阻塞（这是
/// "控制面/运行面分离"的落点，消"卡顿"）。
pub(crate) fn runtime_loop(mut ph: RtPeriph, bus: Arc<Mutex<Bus>>) {
    rr3_info(
        "periph",
        "运行面线程起（独占 I2C0 + LEDC；表情/舵机/扫描全在此面）",
    );
    loop {
        let job = lock_bus(&bus).jobs.pop_front();
        match job {
            Some(job) => exec_job(&mut ph, &bus, job),
            None => {
                autonomous_tick(&mut ph, &bus);
                thread::sleep(Duration::from_millis(RUNTIME_TICK_MS));
            }
        }
        // W3-3 运行面心跳（motion + ui）：每完成一件作业/一拍自主节拍即续命。
        // 长作业（SCAN ≈12 s）另有逐点心跳，见 [`rt_scan`]。
        rr3_beat_rt();
        // 供电形态分支：舵机独立供电时保持 50Hz PWM 输出（松脱 duty=0 会让舵机
        // 失脉冲不转/不回位，且非法持力矩）；仅旧共轨供电才在动作结束释放占空。
        if SERVO_INDEPENDENT_POWER {
            if !ph.servo_released {
                if let Err(e) = ph.servo_hold() {
                    rr3_note(&mut ph.servo_log, "舵机保持输出失败", &e);
                }
            }
        } else {
            ph.servo_release();
        }
        // 实际 PWM 脉宽回读镜像（观测面；不等同于记账角，能暴露"没出脉冲"）。
        {
            let (pan_us, tilt_us) = (ph.pwm_us(Axis::Pan), ph.pwm_us(Axis::Tilt));
            let mut b = lock_bus(&bus);
            b.st.pan_pwm_us = pan_us;
            b.st.tilt_pwm_us = tilt_us;
        }
        // 批N41：**运行面不再每拍 bit-bang I2C**。真板实测 SCAN/密集动作中反复
        // 把 I2C 引脚切 GPIO 再交还可触发复位；自愈收口到两条真需要的路径：
        // boot 解卡（i2c_bus_unstick）与 I2C 写失败（i2c_write_retry → force recover）。
        // 没有 OLED 写失败就不需要动总线；下一次写失败会自动 force 恢复并重试。
    }
}

/// 执行一件硬件作业（脱锁慢跑阶段——只在需要读状态时短暂持锁取快照）。
/// 分派表只做路由，逐臂实现分居下列 `job_*` 函数，便于逐条判读与取证。
fn exec_job(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>, job: Job) {
    match job {
        Job::RedrawOled => rt_redraw_angle(ph, bus),
        Job::Move { pan, tilt } => job_move(ph, bus, pan, tilt),
        Job::Scan => scan::rt_scan(ph, bus),
        Job::RenderCapsules => job_capsules(ph, bus),
        Job::RenderFrame(frame) => job_frame(ph, &frame),
        Job::SampleRail => scan::job_rail(ph, bus),
    }
}

/// 角度行刷新（`RedrawOled` 作业臂与自主节拍的扫摆后刷新共用）：刷前重读共享
/// 状态，帧/表情模式各自整屏（互不叠加），状态屏由 `status_mode` 独立选择。
fn rt_redraw_angle(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) {
    let (text, pan, tilt, status, skip) = {
        let b = lock_bus(bus);
        (
            b.st.last_text.clone(),
            b.st.pan_deg,
            b.st.tilt_deg,
            b.st.status_mode,
            b.st.frame_mode || b.st.expr_mode,
        )
    };
    if skip {
        return;
    }
    let r = if status {
        ph.oled_status_screen(
            board::raw_to_ui(Axis::Pan, pan),
            board::raw_to_ui(Axis::Tilt, tilt),
        )
    } else {
        ph.oled_show(&text, pan, tilt)
    };
    match r {
        Ok(()) => ph.row_log.reset(),
        Err(e) => rr3_note(&mut ph.row_log, "显示刷新失败", &e),
    }
}

/// 舵机移动作业（`Move` 臂）：执行 + 提交硬件真值 + 成功/失败两半取证。
fn job_move(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>, pan: Option<u32>, tilt: Option<u32>) {
    if pan.is_none() && tilt.is_none() {
        // 双轴皆空 = 停轴（S40-1 `release` 臂）：真撤脉冲并置停轴态，防保持环反手激磁。
        ph.servo_release();
        rr3_info("periph", "舵机释放（两轴 PWM 脉冲撤销，松脱不保持力矩）");
        return;
    }
    let ok = rt_move(ph, pan, tilt);
    // **提交硬件真值**（稳健性修复，与命令面"不写前记账"配对）：无论成功
    // 与否都把运行面 ledger（机制核记账角，只有 `servo_set` 成功才推进）
    // 镜像进共享状态——成功 = 目标角，失败 = 真实残留角。于是 `INFO`/帧面
    // 读到的角永远是"已到达过的角"，且后续移动的起点与上报一致（旧版：
    // 命令面先写 `st`、失败不回滚，两份账本分裂 = 上报假姿态）。
    {
        let mut b = lock_bus(bus);
        b.st.pan_deg = ph.pan_deg();
        b.st.tilt_deg = ph.tilt_deg();
    }
    if ok {
        move_done(ph, pan, tilt);
    } else {
        move_fail(bus, pan, tilt);
    }
}

/// 角度参数的外部呈现：`Some(90)` → `"90"`，缺省 → `"-"`。
fn deg_txt(v: Option<u32>) -> String {
    v.map_or_else(|| "-".into(), |d| d.to_string())
}

/// 移动成功半臂：姿态到位回读（**硬件侧证据**：直接读 LEDC 寄存器换算，不听
/// 记账角；只回读本次请求的轴——未动的轴 duty 可能为 0，换算无意义）。
fn move_done(ph: &RtPeriph, pan: Option<u32>, tilt: Option<u32>) {
    let rd = |axis: Axis, req: Option<u32>| match req {
        None => String::from("-"),
        Some(_) => format!(
            "{}°",
            duty_to_deg(
                match axis {
                    Axis::Pan => ph.pan.get_duty(),
                    Axis::Tilt => ph.tilt.get_duty(),
                },
                DUTY_MIN,
                DUTY_MAX,
            )
        ),
    };
    rr3_info(
        "periph",
        &format!(
            "姿态到位 pan={} tilt={}（LEDC 回读 pan={} tilt={}，记账 {}°/{}°）",
            deg_txt(pan),
            deg_txt(tilt),
            rd(Axis::Pan, pan),
            rd(Axis::Tilt, tilt),
            ph.pan_deg(),
            ph.tilt_deg()
        ),
    );
}

/// 移动失败半臂（批N12 件一：敞口 16 第一问缺码半边）：`rt_move` 内部虽有逐轴
/// `eprintln`，但作业级失败必须计数并回宿主（全案 §20.5 "返回值被丢弃"的残留
/// 形态）。失败行带稳定前缀＋累计值（串口取证 grep 判据），并照 SCAN/SampleRail
/// 先例走 outbox `ERR` 行回宿主。
fn move_fail(bus: &Arc<Mutex<Bus>>, pan: Option<u32>, tilt: Option<u32>) {
    let n = {
        let mut b = lock_bus(bus);
        b.st.move_fail_events = b.st.move_fail_events.saturating_add(1);
        b.st.move_fail_events
    };
    rr3_warn(
        "periph",
        &format!(
            "Move 失败 pan={} tilt={}（累计 {n}）",
            deg_txt(pan),
            deg_txt(tilt)
        ),
    );
    outbox_push(
        bus,
        format!(
            "ERR Move 失败 pan={} tilt={}（累计 {n}）",
            deg_txt(pan),
            deg_txt(tilt)
        ),
    );
}

/// 表情重绘（`RenderCapsules` 臂）：慢 I2C 只在运行面发生。
fn job_capsules(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) {
    let style = {
        let b = lock_bus(bus);
        b.st.base
    };
    if let Err(e) = ph.capsules_degrading(style) {
        rr3_note(&mut ph.expr_log, "胶囊眼渲染失败", &e);
    } else {
        ph.expr_log.reset();
    }
}

/// 点阵帧渲染（`RenderFrame` 臂）。
fn job_frame(ph: &mut RtPeriph, frame: &[u8; 8]) {
    if let Err(e) = ph.render_frame(frame) {
        rr3_note(&mut ph.frame_log, "点阵渲染失败", &e);
    } else {
        ph.frame_log.reset();
    }
}

/// 舵机移动（**串行降级核心**）：单轴直动；双轴**先 pan 到位 → 整定
/// [`AXIS_SETTLE_MS`] → 再 tilt**——任一时刻只驱动一轴，把两轴并行的峰值电流摊开
/// （适配板载 5V 直供、无 UBEC 场景）。pan 失败则不动 tilt（fail-closed，绝不留
/// 两轴同时拉电）。
fn rt_axis(ph: &mut RtPeriph, axis: Axis, target: u32, what: &str) -> bool {
    match ph.servo_set(axis, target) {
        Ok(_) => {
            ph.servo_log.reset();
            true
        }
        Err(e) => {
            rr3_note(&mut ph.servo_log, what, &e);
            false
        }
    }
}

fn rt_move(ph: &mut RtPeriph, pan: Option<u32>, tilt: Option<u32>) -> bool {
    if let Some(p) = pan {
        if !rt_axis(ph, Axis::Pan, p, "pan 移动失败") {
            return false;
        }
    }
    if let Some(t) = tilt {
        if pan.is_some() {
            thread::sleep(Duration::from_millis(AXIS_SETTLE_MS)); // 先左右到位再俯仰
        }
        if !rt_axis(ph, Axis::Tilt, t, "tilt 移动失败") {
            return false;
        }
    }
    true
}

/// 运行面自主节拍（无作业时 10ms 一拍）：**决策段持锁纯算，渲染/驱动段脱锁慢跑**
/// ——慢 I2C 不阻塞控制面命令吞吐。分段见下：轨压采样 / 表情微动作 / 自主扫摆 /
/// 角度行刷新，各自独立取证。
fn autonomous_tick(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) {
    tick_rail(ph, bus);
    let expr_next = { lock_bus(bus).st.expr_timeout_tick() };
    if let Some((expr, hold_ms)) = expr_next {
        crate::state::rr3_expr_temp(bus, expr, hold_ms);
    }
    let (render, mv, refresh) = {
        let mut b = lock_bus(bus);
        let st = &mut b.st;
        let render = st.anim_decide();
        let (mv, refresh) = st.wander_decide();
        (render, mv, refresh)
    };
    tick_anim(ph, render);
    tick_wander(ph, bus, mv);
    if refresh {
        rt_redraw_angle(ph, bus);
    }
}

/// 5V 轨周期采样 + 欠压判定（**机制面**，方案A Q1/Q2）：到点采一次、喂判定核，
/// 写档位/计数入共享状态（`INFO` 观测面 + `servo_set` 拒动判据）。失败只打站不
/// panic。
fn tick_rail(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>) {
    if now_ms() >= ph.next_rail_ms {
        ph.next_rail_ms = now_ms() + RAIL_SAMPLE_PERIOD_MS;
        match scan::sample_rail(ph, bus) {
            Ok(_) => ph.rail_log.reset(),
            Err(e) => rr3_note(&mut ph.rail_log, "轨压周期采样失败", &e),
        }
    }
}

/// 表情微动作渲染（决策已在持锁段完成，此处只驱动）。
fn tick_anim(ph: &mut RtPeriph, render: Option<crate::face::EyeStyle>) {
    if let Some(style) = render {
        if let Err(e) = ph.capsules_degrading(style) {
            rr3_note(&mut ph.expr_log, "表情微动作渲染失败", &e);
        } else {
            ph.expr_log.reset();
        }
    }
}

/// 自主扫摆单步驱动 + 失败回填（批N12 件一：失败计数走静默观测面，同
/// `selfheal_skipped` 口径——不刷 outbox 打扰宿主，Move 作业失败才回包）。
fn tick_wander(ph: &mut RtPeriph, bus: &Arc<Mutex<Bus>>, mv: Option<(Axis, u32)>) {
    let Some((axis, deg)) = mv else { return };
    if let Err(e) = ph.servo_set(axis, deg) {
        rr3_note(&mut ph.servo_log, "扫摆驱动失败", &e);
        let mut b = lock_bus(bus);
        b.st.move_fail_events = b.st.move_fail_events.saturating_add(1);
        // 决策段先推进了 `st` 角度，驱动失败即**回填真实角**（不冒领）：
        // 与 `Job::Move` 的提交口径一致，避免自主扫摆场景的账本分裂。
        b.st.pan_deg = ph.pan_deg();
        b.st.tilt_deg = ph.tilt_deg();
    } else {
        ph.servo_log.reset();
    }
}
