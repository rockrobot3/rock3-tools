// SPDX-License-Identifier: Apache-2.0
//! 启动期 I2C0/OLED 装配：解卡 → 驱动安装 → 扫描点名 → init 重试 → boot 画面。
//!
//! 真板诊断面纪律：全链失败只打印 Err 明细并继续跑指令面，不 panic
//! （crate 以 `-Cpanic=immediate-abort` 构建，expect 文案不落地）。
//! 频率档见 board：50k 不是更稳档（真板实锤，见 [`I2C_BAUD_HZ`] 注）。

use std::thread;
use std::time::Duration;

use esp_idf_hal::gpio::{InputPin, OutputPin};
use esp_idf_hal::i2c::{I2cConfig, I2cDriver, I2C0};
use esp_idf_hal::peripheral::Peripheral;
use esp_idf_hal::units::Hertz;

use super::diag;
use crate::board::{raw_to_ui, BOOT_PAN_DEG, BOOT_TILT_DEG, I2C_BAUD_HZ, OLED_ADDR, UART2_BAUD_HZ};
use crate::log::{rr3_info, rr3_warn};
use crate::oled::{i2c_bus_unstick, i2c_scan, oled_init, oled_text_full};
use crate::servo::Axis;

/// I2C 扫描结果点名（OLED 在列 ✓ / 不在列 ✗）。
fn i2c_scan_report(found: &[u8]) {
    if found.contains(&OLED_ADDR) {
        rr3_info(
            "periph",
            &format!("I2C 扫描应答: {found:02X?} —— OLED 0x{OLED_ADDR:02X} 在列 ✓"),
        );
    } else {
        rr3_warn(
            "periph",
            &format!("I2C 扫描应答: {found:02X?} —— 0x{OLED_ADDR:02X} 不在列 ✗（查接线/上拉）"),
        );
    }
}

/// OLED init 重试：100k 档上电电荷泵未稳的瞬态失败，每次隔 1s、最多 5 次；
/// 真板诊断面纪律——失败打印 Err 明细不 panic（panic_abort 下 expect 无消息）。
fn oled_init_retry(i2c: &mut I2cDriver) -> bool {
    for attempt in 1..=5u32 {
        match oled_init(i2c) {
            Ok(()) => {
                rr3_info(
                    "periph",
                    &format!("OLED init ✓（100k 档第 {attempt} 次过）"),
                );
                return true;
            }
            Err(e) => {
                rr3_warn(
                    "periph",
                    &format!("OLED 100k init 第 {attempt}/5 次失败: {e}"),
                );
                if attempt < 5 {
                    thread::sleep(Duration::from_secs(1));
                }
            }
        }
    }
    false
}

/// boot 全屏四行中文（16px 字库直证；不叠加表情/角度等其它内容）。
fn oled_boot_rows(i2c: &mut I2cDriver) {
    let pan = raw_to_ui(Axis::Pan, BOOT_PAN_DEG);
    let tilt = raw_to_ui(Axis::Tilt, BOOT_TILT_DEG);
    let boot_text = format!("洛克三号\n外设底座\n串口 {UART2_BAUD_HZ}\nP{pan:03} T{tilt:03}");
    match oled_text_full(i2c, &boot_text) {
        Ok(()) => rr3_info("periph", "OLED ✓ boot 全屏文本已出（4 行中文字库）"),
        Err(e) => rr3_warn("periph", &format!("boot 全屏文本写失败: {e}")),
    }
}

/// OLED 装配面：扫描点名 → init 重试 → boot 画面；全程不 panic（终败继续跑指令面）。
fn oled_boot(i2c: &mut I2cDriver) {
    let found = i2c_scan(&mut crate::ports_impl::rr3_esp_i2c(&mut *i2c));
    i2c_scan_report(&found);
    if oled_init_retry(i2c) {
        oled_boot_rows(i2c);
    } else {
        rr3_info(
            "periph",
            "OLED init 终败（100k 档 5 次）——不 panic 继续跑指令面（查上拉/接线/供电）",
        );
    }
}

/// I2C0 + OLED 装配：装驱动前先解卡（欠压复位后 SSD1306 常抱死 SDA→总线全黑）。
/// 批N41：注入优先、缺席回编译期装配锚（独立部署下 boot 期桥必未连，不能因此
/// 永久拒解）；false 只代表 9 时钟后 SDA 仍低（模块未上电/硬短/线松），不阻断 boot。
pub(super) fn open_oled<S, C>(
    i2c0: impl Peripheral<P = I2C0> + 'static,
    sda: impl Peripheral<P = S> + 'static,
    scl: impl Peripheral<P = C> + 'static,
) -> Result<I2cDriver<'static>, String>
where
    S: InputPin + OutputPin + 'static,
    C: InputPin + OutputPin + 'static,
{
    // SAFETY：启动期在 I2C 驱动安装之前、单线程上下文调用；函数只按注入/装配锚
    // 的引脚号操作 GPIO，不同时存在 I2C 事务（见 `i2c_bus_unstick` 的契约）。
    if unsafe { i2c_bus_unstick() } {
        rr3_info("periph", "I2C boot 解卡 ✓（SDA 本已高或已释放）");
    } else {
        rr3_warn("periph", "I2C boot 解卡未释（9 时钟后 SDA 仍低：模块未上电/硬短/线松）——继续 boot，运行面自愈将退避重试");
    }
    let config = I2cConfig::new()
        .baudrate(Hertz(I2C_BAUD_HZ))
        .sda_enable_pullup(true)
        .scl_enable_pullup(true);
    let mut i2c = I2cDriver::new(i2c0, sda, scl, &config).map_err(diag::i2c0_fail)?;
    // 扫描点名 → init 重试 → boot 画面（真板诊断面纪律：失败打印 Err 明细不 panic）
    oled_boot(&mut i2c);
    Ok(i2c)
}
