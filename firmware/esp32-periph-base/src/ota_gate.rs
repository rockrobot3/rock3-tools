// SPDX-License-Identifier: Apache-2.0
//! ESP OTA 启动确认门（0.0.8 R3-b）：健康门稳定 10s 后确认，超时 30s 交引导器回滚。

use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use esp_idf_sys::{
    esp_ota_get_running_partition, esp_ota_get_state_partition, esp_ota_img_states_t,
    esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY, esp_ota_mark_app_valid_cancel_rollback,
    nvs_close, nvs_commit, nvs_get_str, nvs_handle_t, nvs_open, nvs_open_mode_t_NVS_READONLY,
    nvs_open_mode_t_NVS_READWRITE, nvs_set_str, ESP_OK,
};
use rr_periph_proto::ota_gate::{Rr3OtaAction, Rr3OtaGate, Rr3OtaHealth};

use crate::ota::rr3_part_label;

static OTA_WORD: Mutex<&'static str> = Mutex::new("待确认");
static OTA_PERIPH: AtomicBool = AtomicBool::new(false);

const RR3_OTA_LAST_KEY: &str = "ota.last";
const RR3_OTA_LAST_MAX: usize = 64;
/// 确认门线程栈（矩阵分项投影；Wi-Fi 后碎片堆最大连续块约 8KB，取 6KB）。
const OTA_GATE_STACK: usize = crate::res_gen::RR3_ST_OTA_GATE;

/// 状态面/面板展示的确认门词（待确认/已确认/已回滚）。
pub(crate) fn rr3_ota_word() -> &'static str {
    *OTA_WORD.lock().unwrap_or_else(|e| e.into_inner())
}

fn rr3_ota_word_set(w: &'static str) {
    *OTA_WORD.lock().unwrap_or_else(|e| e.into_inner()) = w;
}

fn rr3_ota_last_get() -> Option<String> {
    let ns = CString::new(crate::cred::RR3_CRED_NAMESPACE).ok()?;
    let k = CString::new(RR3_OTA_LAST_KEY).ok()?;
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 为本地零初始化句柄槽；CString 活到调用结束。
    let opened = unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READONLY, &mut h) };
    if opened != ESP_OK {
        return None;
    }
    let mut buf = [0u8; RR3_OTA_LAST_MAX + 1];
    let mut len = buf.len();
    // SAFETY：h 来自成功 nvs_open；buf/len 有效且容量已给足。
    let r = unsafe { nvs_get_str(h, k.as_ptr(), buf.as_mut_ptr().cast(), &mut len) };
    // SAFETY：h 唯一持有者在此关闭，之后不再使用。
    unsafe { nvs_close(h) };
    if r != ESP_OK {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end]).ok().map(str::to_string)
}

fn rr3_ota_last_set(v: &str) {
    let Ok(ns) = CString::new(crate::cred::RR3_CRED_NAMESPACE) else {
        return;
    };
    let Ok(k) = CString::new(RR3_OTA_LAST_KEY) else {
        return;
    };
    let Ok(val) = CString::new(v) else {
        return;
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY：h 为本地零初始化句柄槽；CString 活到调用结束。
    if unsafe { nvs_open(ns.as_ptr(), nvs_open_mode_t_NVS_READWRITE, &mut h) } != ESP_OK {
        crate::log::rr3_warn("ota", "确认结果写 NVS 失败（nvs_open）");
        return;
    }
    // SAFETY：h 有效；键值 CString 活到调用结束。
    let r = unsafe { nvs_set_str(h, k.as_ptr(), val.as_ptr()) };
    // SAFETY：同一句柄顺序提交并关闭。
    let c = unsafe { nvs_commit(h) };
    unsafe { nvs_close(h) };
    if r != ESP_OK || c != ESP_OK {
        crate::log::rr3_warn("ota", &format!("确认结果写 NVS 失败 set={r} commit={c}"));
    }
}

struct Rr3OtaProbe {
    label: String,
    factory: bool,
    pending: bool,
}

fn rr3_ota_probe() -> Rr3OtaProbe {
    // SAFETY：IDF 全局分区表在 boot 前已初始化；空指针在下方显式拦截。
    unsafe {
        let part = esp_ota_get_running_partition();
        if part.is_null() {
            return Rr3OtaProbe {
                label: "unknown".into(),
                factory: false,
                pending: false,
            };
        }
        let label = rr3_part_label(part);
        if label == "factory" {
            return Rr3OtaProbe {
                label,
                factory: true,
                pending: false,
            };
        }
        let mut state: esp_ota_img_states_t = 0;
        let err = esp_ota_get_state_partition(part, &mut state);
        if err != ESP_OK {
            crate::log::rr3_warn("ota", &format!("运行分区 {label} 状态不可读 err={err}"));
            return Rr3OtaProbe {
                label,
                factory: false,
                pending: false,
            };
        }
        Rr3OtaProbe {
            label,
            factory: false,
            pending: state == esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY,
        }
    }
}

fn rr3_ota_health(p: &Rr3OtaProbe) -> Rr3OtaHealth {
    Rr3OtaHealth {
        periph_ready: OTA_PERIPH.load(Ordering::Acquire),
        services_ready: crate::autonomy::rr3_health_ready().is_ok()
            && !crate::degrade::rr3_critical(),
        audio_ready: crate::autonomy::rr3_audio_ready().is_ok(),
        config_ok: crate::cloud::rr3_dialog_cfg().is_ok(),
        dialog_idle: crate::cloud::rr3_cloud_idle(),
        factory: p.factory,
        pending_verify: p.pending,
    }
}

fn rr3_ota_mark() -> i32 {
    // SAFETY：IDF 官方回滚确认入口，无指针参数。
    unsafe { esp_ota_mark_app_valid_cancel_rollback() }
}

fn rr3_ota_gate_boot(p: &Rr3OtaProbe) -> bool {
    if let Some(last) = rr3_ota_last_get() {
        crate::log::rr3_info("ota", &format!("上次 ota_confirm 结果={last}"));
    }
    if p.factory {
        rr3_ota_word_set("出厂槽(不确认)");
        rr3_ota_last_set("factory");
        crate::log::rr3_info("ota", "confirm=FactoryReport slot=factory（只报告不确认）");
        return false;
    }
    if !p.pending {
        let rolled = rr3_ota_last_get().is_some_and(|s| s.starts_with("timeout"));
        rr3_ota_word_set(if rolled { "已回滚" } else { "已确认" });
        crate::log::rr3_info(
            "ota",
            &format!(
                "confirm={} slot={} state=非PENDING_VERIFY",
                if rolled { "RolledBack" } else { "AlreadyValid" },
                p.label
            ),
        );
        return false;
    }
    rr3_ota_word_set("待确认");
    true
}

fn rr3_ota_gate_confirm(p: &Rr3OtaProbe) {
    let e = rr3_ota_mark();
    if e == ESP_OK {
        rr3_ota_word_set("已确认");
        rr3_ota_last_set("confirmed");
        crate::log::rr3_info(
            "ota",
            &format!("confirm=PASS slot={}（健康门稳定通过，取消回滚）", p.label),
        );
    } else {
        rr3_ota_word_set("未确认(待回滚)");
        rr3_ota_last_set("timeout:mark-fail");
        crate::log::rr3_warn(
            "ota",
            &format!(
                "confirm=FAIL slot={} mark err={e}（下次复位将回滚）",
                p.label
            ),
        );
    }
}

fn rr3_ota_gate_timeout(p: &Rr3OtaProbe, r: &'static str) {
    rr3_ota_word_set("未确认(待回滚)");
    rr3_ota_last_set(&format!("timeout:{r}"));
    crate::log::rr3_warn(
        "ota",
        &format!(
            "confirm=TIMEOUT slot={} reason={r}（超时未确认，复位后由引导器回滚）",
            p.label
        ),
    );
}

fn rr3_ota_gate_step(p: &Rr3OtaProbe, act: Rr3OtaAction) -> bool {
    match act {
        Rr3OtaAction::Confirm => {
            rr3_ota_gate_confirm(p);
            false
        }
        Rr3OtaAction::TimedOut(r) => {
            rr3_ota_gate_timeout(p, r);
            false
        }
        Rr3OtaAction::FactoryReport => {
            rr3_ota_word_set("出厂槽(不确认)");
            rr3_ota_last_set("factory");
            false
        }
        Rr3OtaAction::AlreadyValid => {
            rr3_ota_word_set("已确认");
            false
        }
        Rr3OtaAction::Wait(_) => true,
        Rr3OtaAction::Done => false,
    }
}

fn rr3_ota_gate_loop() {
    let p = rr3_ota_probe();
    if !rr3_ota_gate_boot(&p) {
        return;
    }
    let mut gate = Rr3OtaGate::rr3_new(crate::state::now_ms());
    loop {
        let h = rr3_ota_health(&p);
        let act = gate.rr3_tick(crate::state::now_ms(), &h);
        if !rr3_ota_gate_step(&p, act) {
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// 启动确认门（R3-b）：健康门通过并稳定 10s 后确认；超时 30s 不确认交引导器回滚。
pub(crate) fn rr3_ota_gate_start() {
    OTA_PERIPH.store(true, Ordering::Release);
    let spawned = thread::Builder::new()
        .name("ota-confirm".into())
        .stack_size(OTA_GATE_STACK)
        .spawn(rr3_ota_gate_loop);
    if let Err(e) = spawned {
        crate::degrade::rr3_mark("ota_gate", format!("起确认门线程失败: {e:?}"));
    }
}
