// SPDX-License-Identifier: Apache-2.0
//! 链接参数接力（机制归 `rock3-base/build-support` 单点）+ 控制台波特率注入。
//!
//! esp-idf-sys 的 build 脚本经 `cargo:rustc-link-arg` 发射的 `--ldproxy-linker`
//! 与 sysroot 参数只作用于它自己包内的 bins/examples（它没有 bin，全被丢弃）；
//! 依赖方 bins 必须经 `links = "esp_idf"` 元数据取回转发，否则 ldproxy 因收不到
//! `--ldproxy-linker <gcc>` 而 panic。这一段是机制面，收在
//! `rr3_build_support::rr3_espidf_link` 一处（胜于每个 esp-idf 工程各抄一份）。
//!
//! 本文件只保留自己的**策略**：从 `sdkconfig.defaults[.<mcu>]` 取控制台波特率注入
//! `RR3_CONSOLE_BAUD`，供 boot 横幅打印"本固件日志口归属"（W7 现场"日志读不到"的
//! 第一判据）。叠加序与 IDF 一致：common 先、目标专属后写者胜；缺项回落 IDF 缺省
//! 115200。

use std::fs;

/// 取 `CONFIG_ESP_CONSOLE_UART_BAUDRATE`（形制错/缺项即回落 115200，不 panic）。
fn console_baud(mcu: &str) -> String {
    let mut baud = String::from("115200");
    for f in [
        "sdkconfig.defaults".to_string(),
        format!("sdkconfig.defaults.{mcu}"),
    ] {
        let next = fs::read_to_string(&f).ok().and_then(|txt| {
            txt.lines()
                .filter_map(|line| {
                    line.trim()
                        .strip_prefix("CONFIG_ESP_CONSOLE_UART_BAUDRATE=")
                        .map(|v| v.trim().to_string())
                })
                .last()
        });
        baud = next.unwrap_or(baud);
        println!("cargo:rerun-if-changed={f}");
    }
    baud
}

/// 5V 轨标定表编译期注入（S07-A）：`RR3_ESP32_RAIL_CAL` 指向 JSON 文件则读入并折成
/// 单行（`cargo:rustc-env` 不能带换行）；未设/读失败/空文件 → 空串（运行时按表缺 → 不武装）。
fn rail_cal_text(path: &str) -> String {
    let path = path.trim();
    (!path.is_empty())
        .then(|| {
            fs::read_to_string(path)
                .map(|t| t.replace(&['\n', '\r'][..], " "))
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

fn main() {
    rr3_build_support::rr3_espidf_link();
    let mcu = std::env::var("MCU").unwrap_or_else(|_| "esp32".into());
    println!("cargo:rustc-env=RR3_CONSOLE_BAUD={}", console_baud(&mcu));
    let cal_path = std::env::var("RR3_ESP32_RAIL_CAL").unwrap_or_default();
    println!("cargo:rerun-if-env-changed=RR3_ESP32_RAIL_CAL");
    if !cal_path.trim().is_empty() {
        println!("cargo:rerun-if-changed={}", cal_path.trim());
    }
    println!(
        "cargo:rustc-env=RR3_RAIL_CAL_TEXT={}",
        rail_cal_text(&cal_path)
    );
}
