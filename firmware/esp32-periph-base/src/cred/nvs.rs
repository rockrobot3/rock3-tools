// SPDX-License-Identifier: Apache-2.0
//! NVS 多键事务写：单句柄逐键 `set_str` 后统一 `commit`，失败按旧值整组回滚。

use std::ffi::CString;

use esp_idf_sys::{
    nvs_close, nvs_commit, nvs_handle_t, nvs_open, nvs_open_mode_t_NVS_READWRITE, nvs_set_str,
    ESP_OK,
};

use crate::log::rr3_warn;

/// NVS 多键事务写：同一句柄逐键 `set_str` 后一次 `commit`；任一失败用旧值
/// 整组回滚并尽力提交（杜绝半套配置落盘）。返回 0 成功，否则为首个错误码。
pub(crate) fn rr3_nvs_set_tx(ns: &str, items: &[(&str, &str, &str)]) -> i32 {
    let Ok(cns) = CString::new(ns) else {
        return -1;
    };
    let mut h: nvs_handle_t = 0;
    // SAFETY: 句柄本地零初始化，C 串活到调用结束；open 成功才进入事务。
    let rc = unsafe { nvs_open(cns.as_ptr(), nvs_open_mode_t_NVS_READWRITE, &mut h) };
    if rc != ESP_OK {
        return rc;
    }
    let r = unsafe { rr3_nvs_apply(h, items, false, "写") };
    let _ = (r != ESP_OK).then(|| unsafe { rr3_nvs_apply(h, items, true, "回滚") });
    // SAFETY: h 来自成功的 nvs_open，此处成对关闭且之后不再使用。
    unsafe { nvs_close(h) };
    r
}

/// 事务内逐键写入（`restore=true` 改写回旧值）并统一 commit。
///
/// # Safety
///
/// `h` 必须为已成功打开（READWRITE）且仍有效的句柄；`items` 三项依次为
/// `(键, 旧值, 新值)` 且均为不含 NUL 的合法 UTF-8。
unsafe fn rr3_nvs_apply(
    h: nvs_handle_t,
    items: &[(&str, &str, &str)],
    restore: bool,
    op: &str,
) -> i32 {
    for (key, old, new) in items {
        let val = if restore { old } else { new };
        let Ok(ck) = CString::new(*key) else {
            return -1;
        };
        let Ok(cv) = CString::new(*val) else {
            return -1;
        };
        let r = nvs_set_str(h, ck.as_ptr(), cv.as_ptr());
        if r != ESP_OK {
            rr3_warn("periph", &format!("NVS {op} {key} 失败 err={r:#x}"));
            return r;
        }
    }
    let r = nvs_commit(h);
    if r != ESP_OK {
        rr3_warn("periph", &format!("NVS {op}后提交失败 err={r:#x}"));
    }
    r
}
