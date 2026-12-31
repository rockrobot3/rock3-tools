// SPDX-License-Identifier: Apache-2.0
//! WiFi 底层配置手抄（批913 自 `wifi.rs` 拆出）：`WIFI_INIT_CONFIG_DEFAULT()`
//! 宏展开与 SoftAP 配置两件。起栈/等连/配网事务留父册，本册只做配置面，
//! 改 IDF 版本须同批重抄（版本组合钉在头注）。

use super::*;

/// v5.2.2 `WIFI_INIT_CONFIG_DEFAULT()` 宏展开手抄（[`wifi_init_config_t`]）——
/// 宏不进绑定，裸 sys 必须手抄；字段真值逐项对表**本项目生成 sdkconfig**
/// （target …/esp-idf-sys out/sdkconfig，版本组合已钉 v5.2.2）＋ esp_wifi.h
/// `:252` 宏体，升级 IDF 版本须同批重抄（版本钉死登记表口径）。
/// # Safety: 返回的配置含 IDF 静态全局裸指针，只作只读输入交 esp_wifi_init。
pub(super) unsafe fn wifi_default_config() -> wifi_init_config_t {
    wifi_init_config_t {
        // &g_wifi_osi_funcs（esp_wifi.h :253）
        osi_funcs: std::ptr::addr_of_mut!(g_wifi_osi_funcs),
        // g_wifi_default_wpa_crypto_funcs（:254）
        wpa_crypto_funcs: g_wifi_default_wpa_crypto_funcs,
        static_rx_buf_num: 10,     // CONFIG_ESP_WIFI_STATIC_RX_BUFFER_NUM
        dynamic_rx_buf_num: 32,    // CONFIG_ESP_WIFI_DYNAMIC_RX_BUFFER_NUM
        tx_buf_type: 1,            // CONFIG_ESP_WIFI_TX_BUFFER_TYPE（动态）
        static_tx_buf_num: 0,      // CONFIG_ESP_WIFI_STATIC_TX_BUFFER 未设（动态模式，宏 → 0）
        dynamic_tx_buf_num: 32,    // CONFIG_ESP_WIFI_DYNAMIC_TX_BUFFER_NUM
        rx_mgmt_buf_type: 0,       // CONFIG_ESP_WIFI_DYNAMIC_RX_MGMT_BUF=0（静态）
        rx_mgmt_buf_num: 5,        // CONFIG_ESP_WIFI_RX_MGMT_BUF_NUM_DEF
        cache_tx_buf_num: 0,       // ESP32 无 CACHE_TX（宏 → 0）
        csi_enable: 0,             // CONFIG_ESP_WIFI_CSI_ENABLED 未设
        ampdu_rx_enable: 1,        // CONFIG_ESP_WIFI_AMPDU_RX_ENABLED=y
        ampdu_tx_enable: 1,        // CONFIG_ESP_WIFI_AMPDU_TX_ENABLED=y
        amsdu_tx_enable: 0,        // CONFIG_ESP_WIFI_AMSDU_TX_ENABLED 未设
        nvs_enable: 1,             // CONFIG_ESP_WIFI_NVS_ENABLED=y
        nano_enable: 0,            // CONFIG_ESP_WIFI_NANO_FORMAT_ENABLED 未设
        rx_ba_win: 6,              // CONFIG_ESP_WIFI_RX_BA_WIN
        wifi_task_core_id: 0,      // CONFIG_ESP_WIFI_TASK_PINNED_TO_CORE_0=y（宏 :196）
        beacon_max_len: 752,       // CONFIG_ESP_WIFI_SOFTAP_BEACON_MAX_LEN
        mgmt_sbuf_num: 32,         // CONFIG_ESP_WIFI_MGMT_SBUF_NUM
        feature_caps: 1,           // WIFI_FEATURE_CAPS = WPA3_SAE(1<<0)｜SPIRAM 0｜FTM×2 0
        sta_disconnected_pm: true, // CONFIG_ESP_WIFI_STA_DISCONNECTED_PM_ENABLE=y
        espnow_max_encrypt_num: 7, // CONFIG_ESP_WIFI_ESPNOW_MAX_ENCRYPT_NUM
        magic: WIFI_INIT_CONFIG_MAGIC as i32, // 0x1F2F3F4F——esp_wifi_init 魔法校验
    }
}

/// SoftAP 配置（2026-10-31 独立形态配网面）：AP 常开，SSID/口令由编译期
/// `RR3_BOARD_AP_SSID`/`RR3_BOARD_AP_PASS` 回落缺省（"RR3-BOARD"/"rock3robot"，
/// 非秘密、仓内公开——目的只是局域网配网入口，不承载业务凭据）。
/// 返回 AP 实际 SSID 便于 boot 横幅点名；`Err(i32)` = 某步 ESP-IDF 拒。
///
/// # Safety
///
/// 只能在配置腿起栈线程、`esp_wifi_start` 之前调用；函数直接改写 IDF 全局
/// WiFi 配置，不得与其它 WiFi 配置操作并发。
pub(super) unsafe fn wifi_ap_configure() -> Result<&'static str, i32> {
    let ssid = option_env!("RR3_BOARD_AP_SSID").unwrap_or("RR3-BOARD");
    let pass = option_env!("RR3_BOARD_AP_PASS").unwrap_or("rock3robot");
    let s = ssid.as_bytes();
    let p = pass.as_bytes();
    // 形制：SSID ≤32B（IDF 硬限）、WPA2 口令 8..=63B
    let bad = [s.is_empty(), s.len() > 32, p.len() < 8, p.len() > 63];
    if bad.iter().any(|x| *x) {
        return Err(-1);
    }
    let ap = esp_netif_create_default_wifi_ap();
    if ap.is_null() {
        return Err(-1);
    }
    let _ = AP_NETIF.set(ap as usize);
    let mut cfg: wifi_config_t = std::mem::zeroed();
    cfg.ap.ssid[..s.len()].copy_from_slice(s);
    cfg.ap.password[..p.len()].copy_from_slice(p);
    cfg.ap.ssid_len = s.len() as u8;
    cfg.ap.channel = 1;
    cfg.ap.authmode = wifi_auth_mode_t_WIFI_AUTH_WPA2_PSK;
    cfg.ap.max_connection = 4;
    let r = esp_wifi_set_config(wifi_interface_t_WIFI_IF_AP, &mut cfg);
    if r != ESP_OK {
        return Err(r);
    }
    Ok(ssid)
}
