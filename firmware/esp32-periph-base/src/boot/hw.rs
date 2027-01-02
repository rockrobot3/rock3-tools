// SPDX-License-Identifier: Apache-2.0
//! 外设开箱四件（批912 自 `boot.rs` 拆出）：UART2 指令面（TX 驱动档 CAP_3）、
//! 5V 轨监测、云台两轴 LEDC。装配序与线程编排留父册，本册只做单件开箱与
//! 失败点名，不持有策略。

use esp_idf_hal::gpio::{AnyInputPin, AnyOutputPin, InputPin, OutputPin};
use esp_idf_hal::ledc::{
    config::TimerConfig, LedcDriver, LedcTimerDriver, CHANNEL0, CHANNEL1, TIMER0,
};
use esp_idf_hal::peripheral::Peripheral;
use esp_idf_hal::uart::{UartConfig, UartDriver, UART2};
use esp_idf_hal::units::Hertz;
use esp_idf_sys::EspError;

use crate::board::{
    ADC_RAIL_DIVIDER_DEN, ADC_RAIL_DIVIDER_NUM, LEDC_FREQ_HZ, LEDC_RES_BITS, RAIL_GATE_ARMED,
    RAIL_MILD_MV, RAIL_SEVERE_MV, RR3_BIND_UART2_RX, RR3_BIND_UART2_TX, UART2_BAUD_HZ,
    UART2_RX_RING, UART2_TX_RING,
};
use crate::power::RailMonitor;
use crate::rail_cal::{rr3_rail_cal_armed, rr3_rail_cal_divider, rr3_rail_cal_limits, Rr3RailCal};

use super::diag;
use crate::log::{rr3_info, rr3_warn};

/// UART2 TX 驱动档拉满 CAP_3（判据② 音频上行病害的定案修复，2026-10-16）。根因
/// （真板双探针实锤）：默认档 CAP_2（≈20mA）推不动指令面长跳线 + FT232 接收链路
/// ——长零串（线上持续低电平）期间电平被耦合/漏电抬高，接收端把 0 读成 1（受害区＝
/// 帧头部长零串与 payload 头 212B）；CAP_3（≈40mA）下 27 完整帧位级全对。失败
/// 点名后继续跑，不阻断装配。
pub(super) fn uart_tx_drive() {
    // SAFETY：只按编译期常量引脚号调用 IDF GPIO API，不涉及裸指针/所有权；
    // 失败由返回值判定，不改变任何 Rust 侧状态。
    let res = unsafe {
        esp_idf_sys::gpio_set_drive_capability(
            RR3_BIND_UART2_TX as esp_idf_sys::gpio_num_t,
            esp_idf_sys::gpio_drive_cap_t_GPIO_DRIVE_CAP_3,
        )
    };
    if res != 0 {
        rr3_warn("periph", &format!("UART2 TX(GPIO{RR3_BIND_UART2_TX}) 驱动档 CAP_3 设置失败 err={res}（继续跑，查 esp-idf-sys 对表）"));
    }
}

/// UART2 指令面装配：TX 环 = UART2_TX_RING、RX 环 = UART2_RX_RING（策略面）。
/// TX 环缺省 256B 下整帧写 11.4KB 同步等线速排空 (~59ms@1.5M)，mic 组帧线程被
/// 写调用饿死 → I2S DMA 环溢出丢数（真板实录 [mic] 采样率崩塌）；RX 环缺省
/// 256B 在宿主突发多命令时静默丢字节（2026-10-30 实测 60 条连发丢 15 条）。
pub(super) fn open_uart2<P, Q>(
    uart2: impl Peripheral<P = UART2> + 'static,
    tx: impl Peripheral<P = P> + 'static,
    rx: impl Peripheral<P = Q> + 'static,
) -> Result<UartDriver<'static>, String>
where
    P: OutputPin + 'static,
    Q: InputPin + 'static,
{
    let config = UartConfig::new()
        .baudrate(Hertz(UART2_BAUD_HZ))
        .tx_fifo_size(UART2_TX_RING)
        .rx_fifo_size(UART2_RX_RING);
    let uart = UartDriver::new(
        uart2,
        tx,
        rx,
        None::<AnyInputPin>,
        None::<AnyOutputPin>,
        &config,
    )
    .map_err(diag::uart2_fail)?;
    rr3_info("periph", &format!("UART2 ✓ 指令面 {UART2_BAUD_HZ} @ GPIO{RR3_BIND_UART2_TX}(TX)/GPIO{RR3_BIND_UART2_RX}(RX)（对账锚，board.rs）"));
    uart_tx_drive();
    Ok(uart)
}

/// 5V 轨监测装配（失败不 panic，回 `None`——采样路径据此回 Err，不冒领读数）。
/// `cal` = 标定表装载结果（S07-A）：分压比/双阈值/接闸态由数据驱动，无表回落缺省。
pub(super) fn rail_open(
    rail: Result<RailMonitor, EspError>,
    cal: Option<&Rr3RailCal>,
) -> Option<RailMonitor> {
    rail
        .inspect(|_r| {
            // 测点引脚号不上打印（批N4 件七(c)）：真值以 rr3.set_bindings 注入为准。
            // 分压比/阈值/接闸态按标定表打印（无表回落 board.rs 缺省；2026-11-27 批120
            // 修打印口径漂移：常量已是 2:1，旧文案写死 1:1——假读数比缺读数更坏）。
            let (num, den) =
                rr3_rail_cal_divider(cal, ADC_RAIL_DIVIDER_NUM, ADC_RAIL_DIVIDER_DEN);
            let (mild, severe) =
                rr3_rail_cal_limits(cal, RAIL_MILD_MV, RAIL_SEVERE_MV);
            let armed = rr3_rail_cal_armed(cal, RAIL_GATE_ARMED);
            rr3_info("periph", &format!("5V 轨监测 ✓ ADC1 @ 测点引脚经 rr3.set_bindings 下发（分压 {num}:{den} mild={mild}mV severe={severe}mV，接闸 armed={armed}；RAIL 命令采一次）"));
        })
        .map_err(|e| rr3_warn("periph", &format!("5V 轨监测装配失败（不 panic 继续跑指令面）: {e:?}")))
        .ok()
}

/// 云台两轴装配：timer 与两通道同源（50Hz/14bit 见 board），返回 timer 供调用方
/// 持有——`LedcTimerDriver` 的 Drop 会复位硬件，timer 必须活到进程终局。
pub(super) fn open_servos<P, Q>(
    timer0: impl Peripheral<P = TIMER0> + 'static,
    ch0: impl Peripheral<P = CHANNEL0> + 'static,
    ch1: impl Peripheral<P = CHANNEL1> + 'static,
    pan: impl Peripheral<P = P> + 'static,
    tilt: impl Peripheral<P = Q> + 'static,
) -> Result<
    (
        LedcTimerDriver<'static, TIMER0>,
        LedcDriver<'static>,
        LedcDriver<'static>,
    ),
    String,
>
where
    P: OutputPin + 'static,
    Q: OutputPin + 'static,
{
    let config = TimerConfig::new()
        .frequency(Hertz(LEDC_FREQ_HZ))
        .resolution(LEDC_RES_BITS);
    let timer = LedcTimerDriver::new(timer0, &config).map_err(diag::ledc_timer_fail)?;
    let pan = LedcDriver::new(ch0, &timer, pan).map_err(diag::ledc_pan_fail)?;
    let tilt = LedcDriver::new(ch1, &timer, tilt).map_err(diag::ledc_tilt_fail)?;
    Ok((timer, pan, tilt))
}
