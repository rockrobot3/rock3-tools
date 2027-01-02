// SPDX-License-Identifier: Apache-2.0
//! esp32-periph-base 纯逻辑宿主测试腿：以 `#[path]` 直接编入板侧零平台依赖的
//! 机制件（capture/face/servo 机制核与 rail_cal），在宿主执行其内联 `#[cfg(test)]`
//! 用例——不复制源码、不改板侧实现，补 xtensa 目标本机不可跑时的纯逻辑覆盖。
//! 依赖 I2S/NVS/httpd 等平台面的用例仍归 xtensa 构建腿与真板验收。

/// 测试腿日志桩口：共享件 rail_cal 以 `crate::log::rr3_warn` 取日志出口；
/// 本宿主测试腿只做最小输出，不复制板侧 facade。
pub mod log {
    pub fn rr3_warn(component: &str, msg: &str) {
        eprintln!("[{component}] {msg}");
    }
}

#[path = "../../../firmware/esp32-periph-base/src/degrade.rs"]
pub mod degrade;
/// 自治租约/降级登记纯逻辑（B6 宿主化）：无 ESP 依赖，原 xtensa-only 测试腿
/// 迁入宿主实跑；不复制实现，直接编入板侧源文件。
#[path = "../../../firmware/esp32-periph-base/src/autonomy/lease.rs"]
pub mod lease;

#[path = "../../../firmware/esp32-periph-base/atoms/capture/mech.rs"]
pub mod capture;
#[path = "../../../firmware/esp32-periph-base/atoms/face/mech.rs"]
pub mod face;
#[path = "../../../firmware/esp32-periph-base/src/rail_cal.rs"]
pub mod rail_cal;
#[path = "../../../firmware/esp32-periph-base/atoms/servo/core.rs"]
pub mod servo;
#[path = "../../../firmware/esp32-periph-base/atoms/servo/ext.rs"]
pub mod servo_ext;

#[test]
fn pure_axis_center_inside_travel() {
    for axis in [servo::Axis::Pan, servo::Axis::Tilt] {
        let (lo, hi) = axis.range();
        let center = axis.center_deg();
        assert!(
            lo < center && center < hi,
            "{} 中位 {center} 不在行程 ({lo}, {hi})",
            axis.name()
        );
    }
}

/// U21 规范角映射：生成表投影与档案一致（IB 面 raw 三键 + UI 三键同源）。
#[test]
fn pure_axis_ui_map_matches_profile() {
    let pan = servo::Axis::Pan.ui_map();
    assert_eq!(pan, (60, 120, 90), "pan 规范角 60..120 中位 90");
    let tilt = servo::Axis::Tilt.ui_map();
    assert_eq!(tilt, (-25, 25, 0), "tilt 规范角 -25..25 中位 0");
}
