// SPDX-License-Identifier: Apache-2.0
//! 云配置纯逻辑宿主测试（U22）：字段/口径/事务计划与回滚（inherit/clear/rollback）
//! 以 `#[path]` 直接编入板侧纯逻辑源，宿主实跑不依赖 NVS/esp-idf。

pub mod log {
    pub fn rr3_warn(component: &str, msg: &str) {
        eprintln!("[{component}] {msg}");
    }
}

#[path = "../../../firmware/esp32-periph-base/src/cloud/cfg/fields.rs"]
pub mod fields;
#[path = "../../../firmware/esp32-periph-base/src/cloud/cfg/plan.rs"]
pub mod plan;
#[path = "../../../firmware/esp32-periph-base/src/cloud/cfg/pure/tests.rs"]
mod tests_pure;
