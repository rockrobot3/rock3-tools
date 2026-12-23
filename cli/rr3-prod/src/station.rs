// SPDX-License-Identifier: Apache-2.0
//! 工位配置解析与校验：字段/枚举与 `rock3-contracts/prod/station.schema.json` 同源。

use std::collections::HashSet;

use serde::Deserialize;

use crate::args::{rr3_err, Rr3Err};

pub const RR3_SKUS: [&str; 6] = [
    "esp32-mini",
    "esp32s3-mini",
    "pi4b-solo",
    "rk3566-zero3",
    "spacemit-k1",
    "spacemit-k3",
];
pub(crate) const RR3_CHANNELS: [&str; 3] = ["factory", "stable", "beta"];
pub(crate) const RR3_ACTIONS: [&str; 6] = ["provision", "flash", "test", "rework", "rma", "label"];
const RR3_NETS: [&str; 3] = ["offline", "lan", "online"];
const RR3_ROLES: [&str; 6] = ["provision", "flash", "test", "rework", "rma", "pack"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    pub id: String,
    pub sku: String,
    pub channel: String,
    pub actions: Vec<String>,
    pub limits: String,
    pub net: String,
    pub role: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStation {
    schema: String,
    station: String,
    sku: String,
    channel: String,
    allowed_actions: Vec<String>,
    test_limits_profile: String,
    network_policy: String,
    role: String,
}

pub(crate) fn rr3_station_id_ok(id: &str) -> bool {
    let mut bytes = id.bytes();
    let ok_first = bytes
        .next()
        .is_some_and(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'));
    let ok_rest = bytes.all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'));
    (2..=32).contains(&id.len()) && ok_first && ok_rest
}

fn rr3_check_head(raw: &RawStation) -> Result<(), Rr3Err> {
    if !rr3_station_id_ok(&raw.station) {
        return Err(rr3_err(
            "config",
            format!("station 形制非法: {}", raw.station),
        ));
    }
    let fields = [
        ("schema", raw.schema.as_str(), &["rock3.station.v1"][..]),
        ("sku", raw.sku.as_str(), &RR3_SKUS[..]),
        ("channel", raw.channel.as_str(), &RR3_CHANNELS[..]),
        ("network_policy", raw.network_policy.as_str(), &RR3_NETS[..]),
        ("role", raw.role.as_str(), &RR3_ROLES[..]),
    ];
    for (field, value, allowed) in fields {
        if !allowed.contains(&value) {
            return Err(rr3_err("config", format!("工位字段 {field} 非法: {value}")));
        }
    }
    if !(1..=64).contains(&raw.test_limits_profile.len()) {
        return Err(rr3_err("config", "test_limits_profile 长度越界"));
    }
    Ok(())
}

fn rr3_check_actions(raw: &RawStation) -> Result<(), Rr3Err> {
    if raw.allowed_actions.is_empty() {
        return Err(rr3_err("config", "allowed_actions 不得为空"));
    }
    let mut seen = HashSet::new();
    for action in &raw.allowed_actions {
        if !RR3_ACTIONS.contains(&action.as_str()) {
            return Err(rr3_err("config", format!("未知允许动作 {action}")));
        }
        if !crate::audit::rr3_role_permits(&raw.role, action) {
            return Err(rr3_err(
                "config",
                format!("角色 {} 无权动作 {action}", raw.role),
            ));
        }
        if !seen.insert(action.as_str()) {
            return Err(rr3_err("config", format!("允许动作重复 {action}")));
        }
    }
    Ok(())
}

/// 解析并校验工位配置 TOML；任一处不符合契约即 `config` 拒绝。
pub fn rr3_station_parse(text: &str) -> Result<Station, Rr3Err> {
    let raw: RawStation =
        toml::from_str(text).map_err(|e| rr3_err("config", format!("TOML 解析失败: {e}")))?;
    rr3_check_head(&raw)?;
    rr3_check_actions(&raw)?;
    Ok(Station {
        id: raw.station,
        sku: raw.sku,
        channel: raw.channel,
        actions: raw.allowed_actions,
        limits: raw.test_limits_profile,
        net: raw.network_policy,
        role: raw.role,
    })
}
