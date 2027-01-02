// SPDX-License-Identifier: Apache-2.0
//! 网关配置（NVS `rr3` 命名空间）与面板 JSON 面：host/port/token/mode 存取、
//! 写口 body 纯函数解析与形制校验、读口状态 JSON（token 零回显）。
//!
//! 键：`gw.host`（空=未配置，网关线程空闲）、`gw.port`（1..=65535，缺省 8765）、
//! `gw.token`（可选，仅 Hello 携带，不进日志/读口）、`gw.mode`（gateway|local）。

use std::net::Ipv6Addr;

use super::{rr3_gw_live, rr3_gw_stat_snap};
use crate::log::{rr3_info, rr3_warn};

const RR3_GW_NS: &str = crate::cred::RR3_CRED_NAMESPACE;
const KEY_HOST: &str = "gw.host";
const KEY_PORT: &str = "gw.port";
const KEY_TOKEN: &str = "gw.token";
const KEY_MODE: &str = "gw.mode";
const HOST_MAX: usize = 64;
const TOKEN_MAX: usize = 128;
pub(crate) const RR3_GW_PORT_DEF: u16 = 8765;

/// 语音链路模式：gateway=优先网关（未就绪自动本地回落）；local=仅本地闭环。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rr3GwMode {
    Gateway,
    Local,
}

impl Rr3GwMode {
    pub(crate) fn as_str(&self) -> &'static str {
        if *self == Self::Gateway {
            "gateway"
        } else {
            "local"
        }
    }

    fn parse(s: &str) -> Result<Self, &'static str> {
        if s == "gateway" {
            Ok(Self::Gateway)
        } else if s == "local" {
            Ok(Self::Local)
        } else {
            Err("mode 仅支持 gateway/local")
        }
    }
}

/// 网关连接配置（设备侧真值；token 不回显）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rr3GwCfg {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) mode: Rr3GwMode,
}

impl Default for Rr3GwCfg {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: RR3_GW_PORT_DEF,
            token: String::new(),
            mode: Rr3GwMode::Gateway,
        }
    }
}

/// 面板写口补丁（字段缺席 = 保持现值；`gw_token` 空串 = 清除令牌）。
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Rr3GwPatch {
    pub(crate) host: Option<String>,
    pub(crate) port: Option<u16>,
    pub(crate) token: Option<String>,
    pub(crate) mode: Option<Rr3GwMode>,
}

fn host_ok(s: &str) -> bool {
    let text_ok = (s.len() <= HOST_MAX)
        & s.bytes()
            .all(|b| b.is_ascii_alphanumeric() | matches!(b, b'.' | b'-' | b':' | b'_'));
    text_ok & (!s.contains(':') | s.parse::<Ipv6Addr>().is_ok())
}

fn token_ok(s: &str) -> bool {
    (s.len() <= TOKEN_MAX) & s.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn port_ok(p: u16) -> bool {
    p != 0
}

/// 现读 NVS 配置（缺件/坏形落回缺省；单键坏形不拖累整份配置）。
pub(crate) fn rr3_gw_cfg_get() -> Rr3GwCfg {
    let def = Rr3GwCfg::default();
    let host = crate::cred::rr3_nvs_str_get(RR3_GW_NS, KEY_HOST, HOST_MAX)
        .filter(|s| host_ok(s))
        .unwrap_or_else(|| def.host.clone());
    let port = crate::cred::rr3_nvs_str_get(RR3_GW_NS, KEY_PORT, 6)
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|p| port_ok(*p))
        .unwrap_or(def.port);
    let token = crate::cred::rr3_nvs_str_get(RR3_GW_NS, KEY_TOKEN, TOKEN_MAX)
        .filter(|s| token_ok(s))
        .unwrap_or_default();
    let mode = crate::cred::rr3_nvs_str_get(RR3_GW_NS, KEY_MODE, 8)
        .and_then(|s| Rr3GwMode::parse(&s).ok())
        .unwrap_or(def.mode);
    Rr3GwCfg {
        host,
        port,
        token,
        mode,
    }
}

/// 合并补丁并做形制校验（纯函数）。
pub(crate) fn rr3_gw_patch_apply(
    mut cfg: Rr3GwCfg,
    p: &Rr3GwPatch,
) -> Result<Rr3GwCfg, &'static str> {
    let old_host = std::mem::take(&mut cfg.host);
    cfg.host = p.host.clone().unwrap_or(old_host);
    let old_token = std::mem::take(&mut cfg.token);
    cfg.token = p.token.clone().unwrap_or(old_token);
    cfg.port = p.port.unwrap_or(cfg.port);
    cfg.mode = p.mode.unwrap_or(cfg.mode);
    let Err(e) = rr3_cfg_ok(&cfg) else {
        return Ok(cfg);
    };
    Err(e)
}

fn rr3_cfg_ok(cfg: &Rr3GwCfg) -> Result<(), &'static str> {
    let checks: [(bool, &'static str); 3] = [
        (!host_ok(&cfg.host), "host 须为 ≤64B 的 ASCII 主机名/IP"),
        (!port_ok(cfg.port), "port 须为 1..=65535"),
        (!token_ok(&cfg.token), "gw_token 须为 ≤128B 可打印 ASCII"),
    ];
    checks
        .iter()
        .find(|(bad, _)| *bad)
        .map_or(Ok(()), |(_, e)| Err(*e))
}

/// 写入 NVS 并递增配置代次（网关线程下一轮即重连）；返回落盘后的配置。
pub(crate) fn rr3_gw_cfg_set(p: &Rr3GwPatch) -> Result<Rr3GwCfg, &'static str> {
    let old = rr3_gw_cfg_get();
    let cfg = rr3_gw_patch_apply(old.clone(), p)?;
    let old_port = old.port.to_string();
    let new_port = cfg.port.to_string();
    let items = [
        (KEY_HOST, old.host.as_str(), cfg.host.as_str()),
        (KEY_PORT, old_port.as_str(), new_port.as_str()),
        (KEY_TOKEN, old.token.as_str(), cfg.token.as_str()),
        (KEY_MODE, old.mode.as_str(), cfg.mode.as_str()),
    ];
    let rc = crate::cred::rr3_nvs_set_tx(RR3_GW_NS, &items);
    if rc != 0 {
        rr3_warn("gw", &format!("配置写 NVS 失败 err={rc:#x}"));
        return Err("NVS 写入失败");
    }
    super::GW_EPOCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    rr3_info(
        "gw",
        &format!(
            "配置已更新 host={:?} port={} mode={} token_set={}",
            cfg.host,
            cfg.port,
            cfg.mode.as_str(),
            !cfg.token.is_empty()
        ),
    );
    Ok(cfg)
}

/// 面板写口 body 解析（纯函数，fail-closed：坏类型/越界即拒，未知键忽略）。
pub(crate) fn rr3_gw_parse_body(body: &[u8]) -> Result<Rr3GwPatch, &'static str> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Err("body 非 JSON");
    };
    let Some(obj) = v.as_object() else {
        return Err("body 须为 JSON 对象");
    };
    let p = rr3_p_str(obj, "host", "host 非串").and_then(|host| {
        rr3_p_port(obj).and_then(|port| {
            rr3_p_str(obj, "gw_token", "gw_token 非串").and_then(|token| {
                rr3_p_mode(obj).map(|mode| Rr3GwPatch {
                    host,
                    port,
                    token,
                    mode,
                })
            })
        })
    })?;
    let any = [
        p.host.is_some(),
        p.port.is_some(),
        p.token.is_some(),
        p.mode.is_some(),
    ]
    .into_iter()
    .any(|x| x);
    (!any)
        .then_some(p)
        .ok_or("无有效字段（host/port/mode/gw_token）")
}

fn rr3_p_str(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    bad: &'static str,
) -> Result<Option<String>, &'static str> {
    let Some(x) = obj.get(key) else {
        return Ok(None);
    };
    x.as_str().map(|s| Some(s.to_string())).ok_or(bad)
}

fn rr3_p_port(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<u16>, &'static str> {
    let Some(x) = obj.get("port") else {
        return Ok(None);
    };
    let Some(n) = x.as_u64() else {
        return Err("port 非无符号整数");
    };
    let Ok(port) = u16::try_from(n) else {
        return Err("port 超 65535");
    };
    Ok(Some(port))
}

fn rr3_p_mode(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<Rr3GwMode>, &'static str> {
    let Some(x) = obj.get("mode") else {
        return Ok(None);
    };
    let Some(s) = x.as_str() else {
        return Err("mode 非串");
    };
    Ok(Some(Rr3GwMode::parse(s)?))
}

/// 读口 JSON（配置非密钥面 + 链路观测；token 只出 `token_set` 布尔）。
pub(crate) fn rr3_gw_get_json(cfg: &Rr3GwCfg) -> String {
    let st = rr3_gw_stat_snap();
    serde_json::json!({
        "ok": true,
        "configured": !cfg.host.is_empty(),
        "mode": cfg.mode.as_str(),
        "host": cfg.host,
        "port": cfg.port,
        "token_set": !cfg.token.is_empty(),
        "connected": rr3_gw_live(),
        "state": st.state,
        "last_err": st.last_err,
        "tx_frames": st.tx_frames,
        "rx_frames": st.rx_frames,
        "drop_frames": st.drop_frames,
        "turns": st.turns,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_validate_and_apply() {
        let cfg = Rr3GwCfg::default();
        assert_eq!(
            rr3_gw_patch_apply(cfg.clone(), &Rr3GwPatch::default()),
            Ok(cfg.clone())
        );
        let p = Rr3GwPatch {
            host: Some("192.168.1.9".into()),
            port: Some(8765),
            mode: Some(Rr3GwMode::Local),
            token: Some("abc".into()),
        };
        let got = rr3_gw_patch_apply(cfg.clone(), &p).unwrap_or_default();
        assert_eq!(got.host, "192.168.1.9");
        assert_eq!(got.mode, Rr3GwMode::Local);
        let bad_host = Rr3GwPatch {
            host: Some("bad host!".into()),
            ..Default::default()
        };
        assert!(rr3_gw_patch_apply(cfg.clone(), &bad_host).is_err());
        let bad_port = Rr3GwPatch {
            port: Some(0),
            ..Default::default()
        };
        assert!(rr3_gw_patch_apply(cfg.clone(), &bad_port).is_err());
        let bad_tok = Rr3GwPatch {
            token: Some("has space".into()),
            ..Default::default()
        };
        assert!(rr3_gw_patch_apply(cfg.clone(), &bad_tok).is_err());
        assert!(host_ok("fe80::1"));
        assert!(host_ok("::ffff:192.168.1.9"));
        assert!(!host_ok("fe80:::1"));
        let v6 = Rr3GwPatch {
            host: Some("fe80::1".into()),
            ..Default::default()
        };
        assert_eq!(
            rr3_gw_patch_apply(cfg, &v6).map(|c| c.host),
            Ok("fe80::1".into())
        );
    }

    #[test]
    fn body_parse_and_json() {
        let p = rr3_gw_parse_body(br#"{"host":"10.0.0.2","port":9000,"mode":"gateway"}"#)
            .unwrap_or_default();
        assert_eq!(p.host.as_deref(), Some("10.0.0.2"));
        assert_eq!(p.port, Some(9000));
        assert!(rr3_gw_parse_body(b"{}").is_err());
        assert!(rr3_gw_parse_body(br#"{"port":"x"}"#).is_err());
        assert!(rr3_gw_parse_body(br#"{"mode":"x"}"#).is_err());
        assert!(rr3_gw_parse_body(br#"{"port":70000}"#).is_err());
        let cfg = Rr3GwCfg {
            host: "h".into(),
            port: 8765,
            token: "secret-token".into(),
            mode: Rr3GwMode::Gateway,
        };
        let js = rr3_gw_get_json(&cfg);
        assert!(js.contains("\"token_set\":true"));
        assert!(!js.contains("secret-token"));
    }
}
