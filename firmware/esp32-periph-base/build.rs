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
                .next_back()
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
    if path.is_empty() {
        return String::new();
    }
    fs::read_to_string(path)
        .map(|t| t.replace(&['\n', '\r'][..], " "))
        .unwrap_or_default()
}

/// 固件特性矩阵编译期断言（R5-a）：读取 `firmware-matrix.toml` 的 forbidden_features，
/// 命中即 panic 并给出目标与可读原因（经典档 + cloud 必须编译失败）。
fn feature_assert() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../rock3-contracts/deploy/firmware-matrix.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = fs::read_to_string(&path).unwrap_or_default();
    let target = chip_target();
    let active = active_features();
    for feat in matrix_forbidden(&text, target) {
        if active.contains(&feat) {
            panic!("{}", forbid_msg(target, &feat));
        }
    }
}

fn has_feat(name: &str) -> bool {
    let env_name = format!("CARGO_FEATURE_{}", name.to_uppercase().replace('-', "_"));
    std::env::var(env_name).is_ok()
}

fn chip_target() -> &'static str {
    match (has_feat("esp32"), has_feat("esp32s3")) {
        (true, true) => panic!("esp32 与 esp32s3 两档互斥，禁止同时启用"),
        (true, false) => "esp32-classic",
        (false, true) => "esp32-s3",
        (false, false) => {
            panic!("未选择芯片档 feature：必须启用 esp32 或 esp32s3（见 firmware-matrix.toml）")
        }
    }
}

fn active_features() -> Vec<String> {
    [
        "esp32",
        "esp32s3",
        "voice-local",
        "face",
        "playout",
        "autonomy",
        "cloud",
        "tts",
        "spk-tone",
        "no-http",
    ]
    .iter()
    .filter(|f| has_feat(f))
    .map(|f| (*f).to_string())
    .collect()
}

fn forbid_msg(target: &str, feat: &str) -> String {
    if feat == "cloud" || feat == "tts" {
        return format!("目标 {target} 分区表无 spool，禁止启用 {feat}；可选：改分区或关 cloud");
    }
    format!("目标 {target} 禁止启用 {feat}（见 firmware-matrix.toml）")
}

/// 从矩阵文本提取某目标格的 forbidden_features（简单行扫描，免额外构建依赖）。
fn matrix_forbidden(text: &str, target: &str) -> Vec<String> {
    let mut in_cell = false;
    let mut matched = false;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line == "[[cell]]" {
            in_cell = true;
            matched = false;
            continue;
        }
        if !in_cell {
            continue;
        }
        if let Some(v) = line.strip_prefix("target = \"") {
            matched = v.trim_end_matches('"') == target;
        }
        if matched {
            if let Some(v) = line.strip_prefix("forbidden_features = [") {
                out = v
                    .trim_end_matches(']')
                    .split(',')
                    .map(|x| x.trim().trim_matches('"').to_string())
                    .filter(|x| !x.is_empty())
                    .collect();
            }
        }
    }
    out
}

fn main() {
    rr3_build_support::rr3_espidf_link();
    feature_assert();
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
