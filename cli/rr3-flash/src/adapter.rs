// SPDX-License-Identifier: Apache-2.0
//! 目标适配器分派骨架（0.0.8 R3-a1）：按目标族/芯片映射适配器，声明支持命令集，
//! 矩阵守卫统一把 `na` 格折成 unsupported（退出码 9）并点名原因/可用命令；不再
//! 依赖 family if/else 的通用兜底文案。

use crate::args::Rr3Args;
use crate::err::{rr3_err, Rr3Err, RR3_MANIFEST, RR3_UNSUPPORTED};
use crate::targets::{rr3_target_find, Rr3Target};

/// 覆盖矩阵命令轴（7 目标 × 9 命令；顺序即契约）。
#[cfg(test)]
pub const RR3_MATRIX_CMDS: [&str; 9] = [
    "probe",
    "flash",
    "verify-boot",
    "backup",
    "recover",
    "provision",
    "provision-image",
    "ota-push",
    "install",
];

/// 适配器种类（与 `RR3_ADAPTER_SUPPORT` 表一一对应；门禁按表对账清单矩阵）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rr3AdapterKind {
    EspClassic,
    EspS3,
    Rk3566,
    Block,
    Host,
}

/// 适配器声明表：`(kind, 支持命令集合)`——flash-coverage 门按源码解析本表。
pub const RR3_ADAPTER_SUPPORT: &[(Rr3AdapterKind, &[&str])] = &[
    (
        Rr3AdapterKind::EspClassic,
        &[
            "probe",
            "flash",
            "verify-boot",
            "backup",
            "recover",
            "provision",
            "provision-image",
            "install",
        ],
    ),
    (
        Rr3AdapterKind::EspS3,
        &[
            "probe",
            "flash",
            "verify-boot",
            "backup",
            "recover",
            "provision",
            "provision-image",
            "ota-push",
            "install",
        ],
    ),
    (
        Rr3AdapterKind::Rk3566,
        &[
            "probe",
            "flash",
            "verify-boot",
            "backup",
            "recover",
            "provision",
            "provision-image",
            "install",
        ],
    ),
    (
        Rr3AdapterKind::Block,
        &[
            "probe",
            "flash",
            "verify-boot",
            "backup",
            "recover",
            "provision",
            "provision-image",
            "install",
        ],
    ),
    (
        Rr3AdapterKind::Host,
        &[
            "probe",
            "flash",
            "verify-boot",
            "backup",
            "recover",
            "provision",
            "provision-image",
            "ota-push",
            "install",
        ],
    ),
];

/// 适配器契约（R3-a1 骨架）：声明身份与支持命令集，矩阵守卫统一拒因。
pub trait Rr3TargetAdapter {
    fn rr3_kind(&self) -> Rr3AdapterKind;
    fn rr3_supported(&self) -> &'static [&'static str];
    fn rr3_deny(&self, target: &Rr3Target, cmd: &str) -> Result<(), Rr3Err>;
}

pub struct Rr3Adapter {
    kind: Rr3AdapterKind,
}

impl Rr3TargetAdapter for Rr3Adapter {
    fn rr3_kind(&self) -> Rr3AdapterKind {
        self.kind
    }

    fn rr3_supported(&self) -> &'static [&'static str] {
        RR3_ADAPTER_SUPPORT
            .iter()
            .find(|(k, _)| *k == self.kind)
            .map_or(&[], |(_, cmds)| *cmds)
    }

    fn rr3_deny(&self, target: &Rr3Target, cmd: &str) -> Result<(), Rr3Err> {
        let Some(cell) = target.commands.get(cmd) else {
            return Err(rr3_err(
                RR3_MANIFEST,
                format!("目标 {} 矩阵缺命令格 {cmd}", target.id),
                "检查 image-manifest.toml [target.commands]",
            ));
        };
        let declared = self.rr3_supported().contains(&cmd);
        if cell.status == "supported" && declared {
            return Ok(());
        }
        let why = if cell.status == "na" {
            cell.reason.clone()
        } else if cell.status != "supported" {
            format!("矩阵状态非法（{}）", cell.status)
        } else {
            format!("适配器 {:?} 未实现该命令（矩阵/适配器不一致）", self.kind)
        };
        Err(rr3_err(
            RR3_UNSUPPORTED,
            format!(
                "目标 {} 不支持命令 {cmd}：{why}；可用命令：{}",
                target.id,
                self.rr3_supported().join(",")
            ),
            "运行 `rr3-flash targets --json` 查看能力矩阵与支持命令",
        ))
    }
}

pub fn rr3_adapter_of(target: &Rr3Target) -> Rr3Adapter {
    let kind = match (target.family.as_str(), target.id.as_str()) {
        ("esp32", "esp32-s3") => Rr3AdapterKind::EspS3,
        ("esp32", _) => Rr3AdapterKind::EspClassic,
        ("rockchip", _) => Rr3AdapterKind::Rk3566,
        ("host", _) => Rr3AdapterKind::Host,
        _ => Rr3AdapterKind::Block,
    };
    Rr3Adapter { kind }
}

const RR3_CLI_MAP: [(&str, &str); 8] = [
    ("flash", "flash"),
    ("verify-boot", "verify-boot"),
    ("backup", "backup"),
    ("recover", "recover"),
    ("provision", "provision"),
    ("provision-image", "provision-image"),
    ("ota-push", "ota-push"),
    ("install-distro", "install"),
];

fn rr3_matrix_cmd(cmd: &str) -> Option<&'static str> {
    RR3_CLI_MAP
        .iter()
        .find(|(cli, _)| *cli == cmd)
        .map(|(_, m)| *m)
}

/// 命令入口矩阵守卫：目标/命令格为 na 或适配器未声明即 fail-closed 拒（退出码 9）。
pub fn rr3_matrix_guard(a: &Rr3Args, cmd: &str) -> Result<(), Rr3Err> {
    let Some(m) = rr3_matrix_cmd(cmd) else {
        return Ok(());
    };
    let Ok(tid) = a.req("--target") else {
        return Ok(());
    };
    let Ok(target) = rr3_target_find(tid) else {
        return Ok(());
    };
    let adapter = rr3_adapter_of(&target);
    let _ = adapter.rr3_kind();
    adapter.rr3_deny(&target, m)
}
