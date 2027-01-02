// SPDX-License-Identifier: Apache-2.0
//! 板级启动装配：外设开箱（UART2/I2C0/ADC1/LEDC）→ 两平面线程 → 音频面 → 状态环。
//!
//! 本文件只做**装配序**：引脚真值仍以 `board/pins_*.rs` 对账锚为准，具名引脚
//! （`peripherals.pins.gpioNN`）在本文件的 cfg 分支里显式选择——esp-idf-hal 要求
//! 具体引脚类型，无法由常量构造。机制件（OLED/轨压/采集/播放）各自的头注是
//! 接线与判据真源，本文件不复制；OLED 装配细则住 `boot/oled.rs`，本文件只在
//! 开箱序里调用 `open_oled`。
//!
//! 序列是硬件契约（BOD/时序实证在案）：UART2 先于 I2C0（16/17 打死 I2C 的教训
//! 见 pins_classic 头注）→ OLED 先出表情 → 舵机装配即释放 → 运行面先起、控制面
//! 随后 → 采集中段 → 播放面最后。改序须带真板证据，不靠推断。

use crate::log::rr3_info;
pub(crate) mod caps;
pub(crate) mod diag;
mod hw;
mod markers_gen;
mod oled;
mod report;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[cfg(feature = "esp32s3")]
use esp_idf_hal::gpio::{Gpio15, Gpio16, Gpio17, Gpio18, Gpio6, Gpio7};
#[cfg(feature = "esp32")]
use esp_idf_hal::gpio::{Gpio16, Gpio17, Gpio25, Gpio26, Gpio27, Gpio4};
use esp_idf_hal::i2c::I2cDriver;
use esp_idf_hal::i2s::{I2S0, I2S1};
use esp_idf_hal::ledc::{LedcDriver, LedcTimerDriver, TIMER0};
use esp_idf_hal::peripherals::Peripherals;
use esp_idf_sys::{esp_get_free_heap_size, esp_get_minimum_free_heap_size};

use crate::board::{
    ADC_RAIL_DIVIDER_DEN, ADC_RAIL_DIVIDER_NUM, BOOT_PAN_DEG, BOOT_TILT_DEG, RR3_BIND_LEDC_PAN,
    RR3_BIND_LEDC_TILT,
};
use crate::commands::cmd_loop;
use crate::face::expr_eye_base;
use crate::mic;
use crate::periph::{CtlUart, RtPeriph};
#[cfg(feature = "playout")]
use crate::playout;
use crate::power::RailMonitor;
use crate::res_gen::{RR3_ST_CTL, RR3_ST_RUNTIME};
use crate::runtime::runtime_loop;
#[cfg(feature = "spk-tone")]
use crate::speaker;
use crate::state::{lock_bus, push_job, Bus, Job, PeriphState};

use markers_gen::{RR3_BOOT_FAIL, RR3_BOOT_HALT, RR3_BOOT_READY};
use oled::open_oled;
use report::{boot_banner, ram_point};

/// 运行面装配：初始账角 = 各轴中位锚、判定核两线阈值/接闸态取标定表（无表回落策略面
/// 缺省，`RtPeriph::new` 单点）。**舵机暂不激磁**：装配即经端口释放两轴 duty=0（无脉冲=
/// 舵机松脱），待运行面把开机表情画完再走 `Move` 激磁——板上 5V 直供下舵机一动即拉塌
/// 轨压触发 BOD 复位（真板实录：boot 画面出后 ~0.1s 即 Brownout），"先表情上屏再动舵机"
/// 是可见性优先。
fn init_rt(
    i2c: I2cDriver<'static>,
    pan: LedcDriver<'static>,
    tilt: LedcDriver<'static>,
    rail: Option<RailMonitor>,
    rail_cal: Option<crate::rail_cal::Rr3RailCal>,
) -> RtPeriph {
    let max_duty = pan.get_max_duty();
    let mut rt = RtPeriph::new(i2c, pan, tilt, rail, rail_cal);
    rt.servo_release();
    rr3_info("periph", &format!("LEDC ✓ pan=GPIO{RR3_BIND_LEDC_PAN} tilt=GPIO{RR3_BIND_LEDC_TILT} duty=0（待表情上屏后激磁）max={max_duty}"));
    rt
}

/// 共享总线 + 开机表情/姿态种子：表情**先上屏**（可见性优先：板载 5V 直供下舵机
/// 启动是全板最大电流事件，万一触发 BOD 也要保住已出的表情），随后由运行面走姿态
/// Move——串行降级（先 pan 后 tilt）+ 缓速软启动把两轴电流尖峰摊开摊薄。
fn bus_seed() -> Arc<Mutex<Bus>> {
    let bus = Arc::new(Mutex::new(Bus {
        jobs: VecDeque::new(),
        outbox: VecDeque::new(),
        audio_q: VecDeque::new(),
        st: PeriphState::boot(),
    }));
    {
        let base = expr_eye_base("idle");
        let mut b = lock_bus(&bus);
        b.st.expr_mode = true;
        b.st.frame_mode = false;
        b.st.base = base;
        b.st.last_text = String::from("EXPR idle");
        b.st.anim_reset();
        b.st.drawn = base;
        b.st.pan_deg = BOOT_PAN_DEG;
        b.st.tilt_deg = BOOT_TILT_DEG;
    }
    push_job(&bus, Job::RenderCapsules);
    push_job(
        &bus,
        Job::Move {
            pan: Some(BOOT_PAN_DEG),
            tilt: Some(BOOT_TILT_DEG),
        },
    );
    bus
}

/// 起两平面线程：运行面先起（boot 后即可接作业 + 跑自主节拍），控制面随后。
fn spawn_planes(ctl: CtlUart, rt: RtPeriph, bus: Arc<Mutex<Bus>>) -> Result<(), String> {
    {
        let bus = bus.clone();
        thread::Builder::new()
            .name("periph-runtime".into())
            .stack_size(RR3_ST_RUNTIME)
            .spawn(move || runtime_loop(rt, bus))
            .map_err(diag::rt_thread_fail)?;
    }
    thread::Builder::new()
        .name("periph-ctl".into())
        .stack_size(RR3_ST_CTL)
        .spawn(move || cmd_loop(ctl, bus))
        .map_err(diag::ctl_thread_fail)?;
    Ok(())
}

/// 板侧服务面起序（W3-2b/W4-2b）：自治监督 → 云 TTS worker → httpd → SNTP。
/// TTS worker 先于 httpd 起（`/say` 不撞"未装配"窗）；SNTP 在 httpd 之后（对时
/// 失败不拖慢面板）；dialog worker 由调用方在音频面之前起（W6）；全部按 feature
/// 档条件编译，默认固件零行为变化。
fn start_services(bus: &Arc<Mutex<Bus>>) {
    #[cfg(feature = "autonomy")]
    crate::autonomy::rr3_start();
    #[cfg(feature = "cloud")]
    crate::cloud::spawn_tts(
        bus.clone(),
        crate::dialog::rr3_turn,
        crate::dialog::rr3_turn_spool,
    );
    crate::httpd::rr3_httpd_spawn(bus);
    #[cfg(all(feature = "playout", feature = "voice-local", not(feature = "cloud")))]
    crate::gateway::rr3_gw_start(bus);
    #[cfg(all(feature = "autonomy", feature = "cloud"))]
    crate::sntp::spawn_sntp();
}

/// 主环：周期状态行（观测面）。断开复位由各线程负责，这里只打印。
fn status_loop() -> ! {
    loop {
        thread::sleep(Duration::from_secs(30));
        // SAFETY：两个堆查询都是无参只读的 IDF 系统调用，不触碰 Rust 内存状态。
        let (free, min_free) =
            unsafe { (esp_get_free_heap_size(), esp_get_minimum_free_heap_size()) };
        crate::log::rr3_info(
            "periph",
            &format!("status free={free}B min_free={min_free}B"),
        );
    }
}

/// 音频面外部件（开箱一并取出）：`Peripherals` 字段部分移动后不能再整体传递，
/// 而音频面按硬件契约最后起——脚位在开箱时定型，线程由 [`spawn_audio`] 末段拉起。
#[cfg(feature = "esp32")]
struct AudioFace {
    i2s0: I2S0,
    mic: (Gpio4, Gpio27, Gpio26),
    i2s1: I2S1,
    spk: (Gpio25, Gpio17, Gpio16),
}

#[cfg(feature = "esp32s3")]
struct AudioFace {
    i2s0: I2S0,
    mic: (Gpio6, Gpio15, Gpio7),
    i2s1: I2S1,
    spk: (Gpio16, Gpio18, Gpio17),
}

/// 音频面起序（硬件契约末段）：先采集，后提示音/常驻播放；I2S1 两档互斥。
/// 元组序 = (bclk, din/dout, ws)，与各 spawn 签名同序。
fn spawn_audio(face: AudioFace, bus: &Arc<Mutex<Bus>>) -> Result<(), String> {
    let AudioFace {
        i2s0,
        mic,
        i2s1,
        spk,
    } = face;
    // 采集冒烟：接法与 BCLK 迁移史见 mic.rs 头注（2026-10-20 迁 GPIO4）。
    mic::spawn_mic_smoke(bus.clone(), i2s0, mic.0, mic.1, mic.2)?;
    ram_point("3-mic-smoke");
    // W4-1 提示音验收档（spk-tone）。
    #[cfg(feature = "spk-tone")]
    {
        speaker::spawn_tone(i2s1, spk.0, spk.1, spk.2);
        ram_point("4-spk-tone");
    }
    // W4-2 常驻播放面（tts）：播放线程独占 I2S1 TX。
    #[cfg(feature = "playout")]
    {
        playout::spawn_player(i2s1, spk.0, spk.1, spk.2, bus.clone());
        ram_point("4-spk-play");
    }
    #[cfg(not(any(feature = "spk-tone", feature = "playout")))]
    let _ = (i2s1, spk); // 默认固件不占 I2S1：外部件就地释放
    Ok(())
}

/// 5V 轨测点开箱（S07-A）：按标定表注入分压比，无表回落策略缺省；`rail_open`
/// 同时按表打印生效分压比/阈值/接闸态。
fn open_rail(
    adc: esp_idf_hal::adc::ADC1,
    pin: crate::power::Rr3RailPin,
    cal: Option<&crate::rail_cal::Rr3RailCal>,
) -> Option<RailMonitor> {
    let (num, den) =
        crate::rail_cal::rr3_rail_cal_divider(cal, ADC_RAIL_DIVIDER_NUM, ADC_RAIL_DIVIDER_DEN);
    hw::rail_open(RailMonitor::new(adc, pin, num, den), cal)
}

/// 板级外设开箱（自 rr3_boot 抽出）：按芯片档选脚后逐件装配，返回 LEDC timer、
/// 指令面、运行面与音频面外部件。timer 由调用方持有到进程终局（Drop 会复位硬件）。
fn open_parts(
    p: Peripherals,
) -> Result<
    (
        LedcTimerDriver<'static, TIMER0>,
        CtlUart,
        RtPeriph,
        AudioFace,
    ),
    String,
> {
    // UART2 指令面引脚：classic 18/19；S3 N16R8 41/42（真板订正，见 pins_s3.rs 头注）。
    #[cfg(feature = "esp32")]
    let uart = hw::open_uart2(p.uart2, p.pins.gpio18, p.pins.gpio19)?;
    #[cfg(feature = "esp32s3")]
    let uart = hw::open_uart2(p.uart2, p.pins.gpio41, p.pins.gpio42)?;
    // I2C0 引脚：classic 21/22，S3 8/9（判据①：扫描 0x3C 应答）。
    #[cfg(feature = "esp32")]
    let i2c = open_oled(p.i2c0, p.pins.gpio21, p.pins.gpio22)?;
    #[cfg(feature = "esp32s3")]
    let i2c = open_oled(p.i2c0, p.pins.gpio8, p.pins.gpio9)?;
    // ADC1 5V 轨测点：classic GPIO34=CH6，S3 GPIO1=CH0（S07-A 标定表编译期注入，表缺不武装）。
    let rail_cal = crate::rail_cal_boot::rr3_rail_cal_load();
    #[cfg(feature = "esp32")]
    let rail = open_rail(p.adc1, p.pins.gpio34, rail_cal.as_ref());
    #[cfg(feature = "esp32s3")]
    let rail = open_rail(p.adc1, p.pins.gpio1, rail_cal.as_ref());
    // 云台两轴：classic 32/33，S3 4/5。
    #[cfg(feature = "esp32")]
    let (timer, pan, tilt) = hw::open_servos(
        p.ledc.timer0,
        p.ledc.channel0,
        p.ledc.channel1,
        p.pins.gpio32,
        p.pins.gpio33,
    )?;
    #[cfg(feature = "esp32s3")]
    let (timer, pan, tilt) = hw::open_servos(
        p.ledc.timer0,
        p.ledc.channel0,
        p.ledc.channel1,
        p.pins.gpio4,
        p.pins.gpio5,
    )?;
    #[cfg(feature = "esp32")]
    let audio = AudioFace {
        i2s0: p.i2s0,
        mic: (p.pins.gpio4, p.pins.gpio27, p.pins.gpio26),
        i2s1: p.i2s1,
        spk: (p.pins.gpio25, p.pins.gpio17, p.pins.gpio16),
    };
    #[cfg(feature = "esp32s3")]
    let audio = AudioFace {
        i2s0: p.i2s0,
        mic: (p.pins.gpio6, p.pins.gpio15, p.pins.gpio7),
        i2s1: p.i2s1,
        spk: (p.pins.gpio16, p.pins.gpio18, p.pins.gpio17),
    };
    let rt = init_rt(i2c, pan, tilt, rail, rail_cal);
    Ok((timer, CtlUart { uart }, rt, audio))
}

/// 板级启动总序：外设开箱 → 两平面 → 音频面 → 状态环（永不返回，复位靠 BOD/复位键）。
///
/// 失败收口：任一步返回 Err 即打印完整诊断后显式停机（[`halt`]）——panic 档是
/// `immediate-abort`，`expect` 文案不落地；先打印再停，现场才有可查的一条。
pub(crate) fn rr3_boot() {
    if let Err(e) = rr3_boot_try() {
        halt(e);
    }
}

fn rr3_boot_try() -> Result<(), String> {
    boot_banner();
    // esp-idf-hal 的 take 返回 Result<Peripherals, Peripherals>（Err 是已取走的单例）：
    // 只取"是否拿到"，不读 Err 内容。
    let p = Peripherals::take().map_err(|_| diag::parts_fail())?;
    let (_timer, ctl, rt, audio) = open_parts(p)?;
    let bus = bus_seed();
    ram_point("2-periph-ready");
    // W7-b3b 存储承载：仅无 PSRAM 档起 spool 写线程（启动清扫残留段；擦写读
    // 全在写线程）。S3 有 PSRAM 走内存路径，不占 6 KB 栈与命令队列。
    #[cfg(feature = "cloud")]
    if crate::psram::rr3_psram_total() == 0 {
        crate::spool::rr3_start_spool(crate::cloud::rr3_turn_spool);
    }
    crate::boot::caps::rr3_caps_log();
    crate::log::rr3_info("periph", "boot stage=services begin");
    start_services(&bus);
    crate::log::rr3_info("periph", "boot stage=planes begin");
    spawn_planes(ctl, rt, bus.clone())?;
    crate::log::rr3_info("periph", "boot stage=audio begin");
    spawn_audio(audio, &bus)?;
    // R3-b：确认门在装配完成后起线程，健康门（periph/services/audio/config/dialog
    // idle 稳定 10s）通过才确认；超时 30s 不确认交引导器回滚。
    #[cfg(feature = "cloud")]
    crate::ota_gate::rr3_ota_gate_start();
    crate::log::rr3_info(
        "periph",
        &format!(
            "boot degraded={} count={}",
            crate::degrade::rr3_names(),
            crate::degrade::rr3_count()
        ),
    );
    // 最终就绪行必须是启动期最后一条：verify-boot 以「横幅+芯片+本行」三项齐备
    // 判定成功，此前任何 halt（失败面）都不会被误判成已启动。
    println!("{RR3_BOOT_READY}");
    status_loop()
}

/// 启动失败的统一停机：先把诊断打完整，再 abort——不进入半装配态。
/// 不用 panic/expect：`immediate-abort` 档下 panic 文案不打印。
fn halt(e: String) -> ! {
    eprintln!("[periph] {RR3_BOOT_FAIL}：{e}");
    eprintln!("[periph] {RR3_BOOT_HALT}：不进入半装配态（查上一条诊断；复位键/BOD 重启）");
    std::process::abort()
}
