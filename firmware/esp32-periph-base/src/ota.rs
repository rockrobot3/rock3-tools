// SPDX-License-Identifier: Apache-2.0
//! S3 OTA 接收（N-33）：UART2 行面 OTA 命令 → `esp_ota_*` 写下一更新槽 →
//! 校验/切槽/延迟复位；启动期对 PENDING_VERIFY 运行分区做回滚确认。
//!
//! 协议行格式与接收状态机在 `rr_periph_proto::ota`（宿主 `rr3-flash ota-push`
//! 复用同一份）：本文件只做平台侧 flash 写入与分区状态查询，不重抄协议规则。

use std::ffi::CStr;
use std::thread;
use std::time::Duration;

use esp_idf_sys::{
    esp_ota_abort, esp_ota_begin, esp_ota_end, esp_ota_get_next_update_partition,
    esp_ota_get_running_partition, esp_ota_get_state_partition, esp_ota_handle_t,
    esp_ota_img_states_t, esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY,
    esp_ota_mark_app_valid_cancel_rollback, esp_ota_set_boot_partition, esp_ota_write,
    esp_partition_t, ESP_OK,
};
use rr_periph_proto::ota::{rr3_ota_parse, Rr3OtaReq, Rr3OtaRx};

use crate::state::CtlState;

/// 一次 OTA 会话：协议状态机 + IDF 写句柄 + 目标槽指针（仅控制面线程持有）。
pub(crate) struct Rr3OtaSess {
    rx: Rr3OtaRx,
    handle: esp_ota_handle_t,
    part: *const esp_partition_t,
    label: String,
}

fn rr3_part_label(part: *const esp_partition_t) -> String {
    // SAFETY：part 非空由调用方保证；label 是 IDF 固定 17 字节 NUL 结尾数组。
    unsafe { CStr::from_ptr((*part).label.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn rr3_ota_write(h: esp_ota_handle_t, chunk: &[u8]) -> Result<(), String> {
    // SAFETY：句柄来自本会话 esp_ota_begin；chunk 在本调用期间有效。
    let err = unsafe { esp_ota_write(h, chunk.as_ptr().cast(), chunk.len()) };
    if err == ESP_OK {
        Ok(())
    } else {
        Err(format!("esp_ota_write 失败 err={err}"))
    }
}

fn rr3_ota_abort_h(h: esp_ota_handle_t) {
    // SAFETY：句柄由本会话持有，abort 失败无后续资源可回收（只留日志）。
    let err = unsafe { esp_ota_abort(h) };
    if err != ESP_OK {
        eprintln!("[ota] esp_ota_abort 失败 err={err}");
    }
}

/// 启动期回滚确认：运行分区为 PENDING_VERIFY 时标记有效（取消自动回滚）；
/// factory 与已 VALID 分区只打一行状态，便于现场判断当前运行槽。
pub(crate) fn rr3_ota_boot_confirm() {
    // SAFETY：IDF 全局分区表在 boot 前已初始化；空指针在下方显式拦截。
    unsafe {
        let part = esp_ota_get_running_partition();
        if part.is_null() {
            println!("[ota] 运行分区未知（esp_ota_get_running_partition=null）");
            return;
        }
        let label = rr3_part_label(part);
        if label == "factory" {
            println!("[ota] 运行分区 factory（出厂镜像，无回滚状态）");
            return;
        }
        let mut state: esp_ota_img_states_t = 0;
        let err = esp_ota_get_state_partition(part, &mut state);
        if err != ESP_OK {
            println!("[ota] 运行分区 {label} 状态不可读 err={err}");
            return;
        }
        if state != esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
            println!("[ota] 运行分区 {label} state={state}（无需回滚确认）");
            return;
        }
        let e = esp_ota_mark_app_valid_cancel_rollback();
        if e == ESP_OK {
            println!("[ota] 运行分区 {label} 待验证 → 标记有效（取消回滚）");
        } else {
            println!("[ota] 运行分区 {label} 标记有效失败 err={e}（下次复位将回滚）");
        }
    }
}

fn rr3_ota_begin(total: usize, crc: u32, ctl: &mut CtlState) -> Result<String, String> {
    if ctl.ota.is_some() {
        return Err("ota 会话进行中（先 OTA ABORT 或完成 END）".into());
    }
    let rx = Rr3OtaRx::rr3_begin(total, crc)?;
    // SAFETY：IDF 分区表全局只读；返回 null 即无可用 OTA 槽（非 S3 表/已满）。
    let part = unsafe { esp_ota_get_next_update_partition(std::ptr::null()) };
    if part.is_null() {
        return Err("ota 无可用更新槽（查分区表是否含 ota_0/ota_1）".into());
    }
    let label = rr3_part_label(part);
    let cap = unsafe { (*part).size } as usize;
    if total > cap {
        return Err(format!("ota 镜像 {total}B 超出目标槽 {label} 容量 {cap}B"));
    }
    let mut handle: esp_ota_handle_t = 0;
    // SAFETY：part 非空、handle 输出指针有效；total 作为镜像尺寸便于按需擦除。
    let err = unsafe { esp_ota_begin(part, total, &mut handle) };
    if err != ESP_OK {
        return Err(format!("esp_ota_begin 失败 err={err}（槽 {label}）"));
    }
    println!("[ota] BEGIN total={total}B crc={crc:08x} target={label} cap={cap}B");
    ctl.ota = Some(Rr3OtaSess {
        rx,
        handle,
        part,
        label: label.clone(),
    });
    Ok(format!(
        "OK ota begin total={total} seq=0 chunk={} target={label}",
        rr_periph_proto::RR3_OTA_CHUNK
    ))
}

fn rr3_ota_data(seq: u32, data: &[u8], ctl: &mut CtlState) -> Result<String, String> {
    let Some(sess) = ctl.ota.as_mut() else {
        return Err("ota 无进行中会话（先 OTA BEGIN）".into());
    };
    let h = sess.handle;
    let res = sess.rx.rr3_data(seq, data, |chunk| rr3_ota_write(h, chunk));
    match res {
        Ok(recv) => {
            let (_, total) = sess.rx.rr3_progress();
            Ok(format!(
                "OK ota data seq={} recv={recv}/{total}",
                sess.rx.rr3_seq()
            ))
        }
        Err(e) => {
            // 写失败/序号错：整会话作废，避免半写状态继续被当作有效会话。
            if let Some(s) = ctl.ota.take() {
                rr3_ota_abort_h(s.handle);
            }
            Err(format!("{e}（会话已中止）"))
        }
    }
}

fn rr3_ota_end(ctl: &mut CtlState) -> Result<String, String> {
    let Some(mut sess) = ctl.ota.take() else {
        return Err("ota 无进行中会话（先 OTA BEGIN）".into());
    };
    if let Err(e) = sess.rx.rr3_end() {
        rr3_ota_abort_h(sess.handle);
        println!("[ota] END 拒收: {e}（已中止会话）");
        return Err(e);
    }
    // SAFETY：handle 来自本会话 begin，且已通过长度/CRC 校验；end 校验镜像合法性。
    let err = unsafe { esp_ota_end(sess.handle) };
    if err != ESP_OK {
        println!("[ota] esp_ota_end 失败 err={err}（镜像未通过 IDF 校验）");
        return Err(format!("esp_ota_end 失败 err={err}（镜像未通过 IDF 校验）"));
    }
    // SAFETY：part 为 get_next_update_partition 返回的有效槽指针。
    let err = unsafe { esp_ota_set_boot_partition(sess.part) };
    if err != ESP_OK {
        println!("[ota] 切换启动分区失败 err={err} target={}", sess.label);
        return Err(format!("esp_ota_set_boot_partition 失败 err={err}"));
    }
    let (recv, total) = sess.rx.rr3_progress();
    println!(
        "[ota] END 校验通过 {recv}/{total}B crc={:08x} → 启动槽切到 {}（等 OTA REBOOT）",
        sess.rx.rr3_expect_crc(),
        sess.label
    );
    Ok(format!(
        "OK ota staged total={total} target={} next=OTA_REBOOT",
        sess.label
    ))
}

fn rr3_ota_status(ctl: &mut CtlState) -> String {
    // SAFETY：查询全局运行分区与状态；空指针/错误在下方降级成文本。
    let (label, state): (String, i32) = unsafe {
        let part = esp_ota_get_running_partition();
        if part.is_null() {
            ("unknown".to_string(), -1)
        } else {
            let l = rr3_part_label(part);
            let mut st: esp_ota_img_states_t = 0;
            let e = esp_ota_get_state_partition(part, &mut st);
            let code = if e == ESP_OK { st as i32 } else { -1 };
            (l, code)
        }
    };
    let prog = match ctl.ota.as_ref() {
        Some(s) => {
            let (recv, total) = s.rx.rr3_progress();
            format!(
                "session=active recv={recv}/{total} seq={} target={}",
                s.rx.rr3_seq(),
                s.label
            )
        }
        None => "session=idle".to_string(),
    };
    format!("OK ota status running={label} state={state} {prog}")
}

fn rr3_ota_reboot(ctl: &mut CtlState) -> Result<String, String> {
    if ctl.ota.is_some() {
        return Err("ota 会话未收尾（先 OTA END 或 OTA ABORT）".into());
    }
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(250));
        println!("[ota] REBOOT → esp_restart");
        // SAFETY：IDF 官方复位入口，调用后不返回。
        unsafe { esp_idf_sys::esp_restart() }
    });
    Ok("OK ota reboot".to_string())
}

fn rr3_ota_abort(ctl: &mut CtlState) -> String {
    match ctl.ota.take() {
        Some(s) => {
            rr3_ota_abort_h(s.handle);
            "OK ota abort".to_string()
        }
        None => "OK ota idle".to_string(),
    }
}

fn rr3_ota_do(req: Rr3OtaReq, ctl: &mut CtlState) -> Result<String, String> {
    match req {
        Rr3OtaReq::Begin { total, crc32 } => rr3_ota_begin(total, crc32, ctl),
        Rr3OtaReq::Data { seq, data } => rr3_ota_data(seq, &data, ctl),
        Rr3OtaReq::End => rr3_ota_end(ctl),
        Rr3OtaReq::Abort => Ok(rr3_ota_abort(ctl)),
        Rr3OtaReq::Status => Ok(rr3_ota_status(ctl)),
        Rr3OtaReq::Reboot => rr3_ota_reboot(ctl),
    }
}

/// UART2 行面 `OTA ...` 命令入口（仅 cloud/S3 full 档编译）。
pub(crate) fn rr3_ota_exec(line: &str, ctl: &mut CtlState) -> Result<String, String> {
    let req = rr3_ota_parse(line)?;
    rr3_ota_do(req, ctl)
}
