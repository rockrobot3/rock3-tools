// SPDX-License-Identifier: Apache-2.0
//! netif IPv4 只读查询（STA/AP 在线判据与地址串）。

use esp_idf_sys::{esp_netif_get_ip_info, esp_netif_ip_info_t, esp_netif_t, ESP_OK};

/// 读取 netif 当前 IPv4 字符串（未连接/未就绪返回空串）。
pub(super) fn netif_ipv4(slot: Option<&usize>) -> String {
    let Some(p) = slot else {
        return String::new();
    };
    let netif = *p as *mut esp_netif_t;
    // SAFETY：slot 为起栈期写入的进程级 netif 句柄，只读查询；零初始化为 C 结构。
    let mut info: esp_netif_ip_info_t = unsafe { std::mem::zeroed() };
    let ok = unsafe { esp_netif_get_ip_info(netif, &mut info) } == ESP_OK && info.ip.addr != 0;
    if !ok {
        return String::new();
    }
    let b = info.ip.addr.to_le_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

/// # Safety: 同 [`rr3_net_up`]；`esp_netif_get_ip_info` 只读传入 netif。
pub(super) unsafe fn netif_has_ip(h: Option<&usize>) -> bool {
    let Some(p) = h else {
        return false;
    };
    let mut info: esp_netif_ip_info_t = std::mem::zeroed();
    esp_netif_get_ip_info(*p as *mut esp_netif_t, &mut info) == ESP_OK && info.ip.addr != 0
}
