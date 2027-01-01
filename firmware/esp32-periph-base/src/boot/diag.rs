// SPDX-License-Identifier: Apache-2.0
//! 板侧启动失败诊断：失败上下文（阶段/失败码/剩余堆/引脚/频率/栈）的单点构造，
//! 返回结构化错误串；不决定控制流。统一收口在 `boot.rs` 的最外层——先打印，再显式停机。

use esp_idf_sys::esp_get_free_heap_size;

use crate::board::{
    I2C_BAUD_HZ, LEDC_FREQ_HZ, LEDC_RES_BITS, RR3_BIND_LEDC_PAN, RR3_BIND_LEDC_TILT,
    RR3_BIND_UART2_RX, RR3_BIND_UART2_TX, UART2_BAUD_HZ,
};
use crate::res_gen::{RR3_ST_CTL, RR3_ST_MIC, RR3_ST_RUNTIME};

/// 失败时剩余堆（字节）；只读查询，不参与分配。
fn free_heap() -> u32 {
    // SAFETY：无参只读 IDF 堆账查询，不触碰 Rust 内存状态。
    unsafe { esp_get_free_heap_size() }
}

/// 结构化失败串统一形制：`stage=<启动阶段> code=<失败码> free=<剩余堆>B detail=<人读原因>`。
pub(super) fn fail(stage: &str, code: &str, detail: String) -> String {
    format!(
        "stage={stage} code={code} free={}B detail={detail}",
        free_heap()
    )
}

pub(super) fn parts_fail() -> String {
    fail(
        "boot",
        "periphs",
        "Peripherals::take 失败：外设已被取走（启动期不应发生，查是否有二次取）".to_string(),
    )
}

pub(super) fn uart2_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "hw",
        "uart2",
        format!(
            "UART2 驱动安装失败 GPIO{RR3_BIND_UART2_TX}/GPIO{RR3_BIND_UART2_RX} @{UART2_BAUD_HZ}: {e:?}"
        ),
    )
}

pub(super) fn i2c0_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "hw",
        "i2c0",
        format!("I2C0 驱动安装失败 @{I2C_BAUD_HZ}Hz: {e:?}（查 SDA/SCL 引脚与上拉）"),
    )
}

pub(super) fn ledc_timer_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "hw",
        "ledc_timer",
        format!("LEDC timer0 配置失败 {LEDC_FREQ_HZ}Hz/{LEDC_RES_BITS:?}: {e:?}"),
    )
}

pub(super) fn ledc_pan_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "hw",
        "ledc_pan",
        format!("LEDC channel0(PAN) 安装失败 GPIO{RR3_BIND_LEDC_PAN}: {e:?}"),
    )
}

pub(super) fn ledc_tilt_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "hw",
        "ledc_tilt",
        format!("LEDC channel1(TILT) 安装失败 GPIO{RR3_BIND_LEDC_TILT}: {e:?}"),
    )
}

pub(super) fn rt_thread_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "planes",
        "rt_thread",
        format!("起运行面线程失败（stack={RR3_ST_RUNTIME}）: {e:?}"),
    )
}

pub(super) fn ctl_thread_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "planes",
        "ctl_thread",
        format!("起控制面线程失败（stack={RR3_ST_CTL}）: {e:?}"),
    )
}

pub(crate) fn mic_thread_fail<E: std::fmt::Debug>(e: E) -> String {
    fail(
        "audio",
        "mic_thread",
        format!("起采集线程失败（stack={RR3_ST_MIC}）: {e:?}"),
    )
}
