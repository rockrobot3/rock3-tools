// SPDX-License-Identifier: Apache-2.0
//! 权限审计事件校验与登记：与 `prod/audit.schema.json` 同源（S48-5）。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, rr3_ts, Rr3Err};
use crate::scan::rr3_append_line;
use crate::station::rr3_station_id_ok;
use crate::unit::rr3_hw_ok;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Provision,
    Flash,
    Test,
    Rework,
    Rma,
    Pack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Login,
    Scan,
    StationCheck,
    Provision,
    Flash,
    Test,
    Rework,
    Rma,
    Upgrade,
    Export,
    Config,
    Label,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditEv {
    pub schema: String,
    pub ts: u64,
    pub actor: String,
    pub role: Role,
    pub action: Action,
    pub target: String,
    pub result: Decision,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub station: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn rr3_audit_ok(e: &AuditEv) -> bool {
    let station_ok = e.station.as_ref().is_none_or(|s| rr3_station_id_ok(s));
    let reason_ok = e.reason.as_ref().is_none_or(|r| r.chars().count() <= 128);
    [
        e.schema == "rock3.audit.v1",
        rr3_hw_ok(&e.actor),
        !e.target.is_empty() & (e.target.chars().count() <= 64),
        station_ok,
        reason_ok,
        rr3_audit_consistent(e),
    ]
    .into_iter()
    .all(|ok| ok)
}

fn rr3_audit_check(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let text = crate::args::rr3_read_text(file)
        .map_err(|e| rr3_err("io", format!("读取审计事件失败 {file}: {e}")))?;
    let ev: AuditEv = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("审计事件解析失败: {e}")))?;
    if !rr3_audit_ok(&ev) {
        return Err(rr3_err("config", "审计事件字段/约束非法"));
    }
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "audit", "event": ev}).to_string()
    } else {
        format!(
            "审计事件 PASS: actor={} target={} ts={}",
            ev.actor, ev.target, ev.ts
        )
    })
}

pub(crate) struct AuditIn<'a> {
    pub actor: &'a str,
    pub role: &'a str,
    pub action: &'a str,
    pub target: &'a str,
    pub result: &'a str,
    pub station: Option<&'a str>,
    pub reason: Option<String>,
}

fn rr3_audit_new(
    actor: &str,
    role_s: &str,
    action_s: &str,
    target: &str,
    result_s: &str,
    rest: &[String],
) -> Result<AuditEv, Rr3Err> {
    let inp = AuditIn {
        actor,
        role: role_s,
        action: action_s,
        target,
        result: result_s,
        station: rr3_req(rest, "--station"),
        reason: rr3_req(rest, "--reason").map(str::to_string),
    };
    rr3_audit_ev(&inp)
}

fn rr3_audit_ev(inp: &AuditIn) -> Result<AuditEv, Rr3Err> {
    let Ok(role) = serde_json::from_value::<Role>(json!(inp.role)) else {
        return Err(rr3_err("usage", format!("未知审计角色: {}", inp.role)));
    };
    let Ok(action) = serde_json::from_value::<Action>(json!(inp.action)) else {
        return Err(rr3_err("usage", format!("未知审计动作: {}", inp.action)));
    };
    let Ok(result) = serde_json::from_value::<Decision>(json!(inp.result)) else {
        return Err(rr3_err("usage", format!("未知审计结果: {}", inp.result)));
    };
    Ok(AuditEv {
        schema: "rock3.audit.v1".into(),
        ts: rr3_ts()?,
        actor: inp.actor.into(),
        role,
        action,
        target: inp.target.into(),
        result,
        station: inp.station.map(str::to_string),
        reason: inp.reason.clone(),
    })
}

pub(crate) fn rr3_actor_ok(actor: &str) -> bool {
    rr3_hw_ok(actor)
}

/// 其他命令内嵌登记审计事件（如扫码动作自动留痕）：同源校验后原子追加。
pub(crate) fn rr3_audit_emit(ledger: &str, inp: &AuditIn) -> Result<(), Rr3Err> {
    let ev = rr3_audit_ev(inp)?;
    if !rr3_audit_ok(&ev) {
        return Err(rr3_err("config", "审计事件字段/约束非法"));
    }
    let line = serde_json::to_string(&ev)
        .map_err(|e| rr3_err("config", format!("审计事件序列化失败: {e}")))?;
    let _lk = crate::fleet::rr3_ledger_lock(ledger)?;
    rr3_append_line(ledger, &line)
}

fn rr3_audit_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(ledger) = rr3_req(rest, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let Some(actor) = rr3_req(rest, "--actor") else {
        return Err(rr3_err("usage", "缺少 --actor"));
    };
    let Some(role_s) = rr3_req(rest, "--role") else {
        return Err(rr3_err("usage", "缺少 --role"));
    };
    let Some(action_s) = rr3_req(rest, "--action") else {
        return Err(rr3_err("usage", "缺少 --action"));
    };
    let Some(target) = rr3_req(rest, "--target") else {
        return Err(rr3_err("usage", "缺少 --target"));
    };
    let Some(result_s) = rr3_req(rest, "--result") else {
        return Err(rr3_err("usage", "缺少 --result"));
    };
    let ev = rr3_audit_new(actor, role_s, action_s, target, result_s, rest)?;
    if !rr3_audit_ok(&ev) {
        return Err(rr3_err("usage", "审计事件字段/约束非法"));
    }
    let line = serde_json::to_string(&ev)
        .map_err(|e| rr3_err("config", format!("审计事件序列化失败: {e}")))?;
    let _lk = crate::fleet::rr3_ledger_lock(ledger)?;
    rr3_append_line(ledger, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "audit", "event": ev}).to_string()
    } else {
        format!("审计登记 PASS: actor={} target={}", ev.actor, ev.target)
    })
}

const ROLE_ALLOWS: [(Role, &[Action]); 6] = [
    (
        Role::Provision,
        &[
            Action::Login,
            Action::StationCheck,
            Action::Provision,
            Action::Scan,
            Action::Export,
            Action::Config,
        ],
    ),
    (
        Role::Flash,
        &[
            Action::Login,
            Action::StationCheck,
            Action::Flash,
            Action::Scan,
            Action::Export,
        ],
    ),
    (
        Role::Test,
        &[
            Action::Login,
            Action::StationCheck,
            Action::Test,
            Action::Scan,
            Action::Export,
            Action::Label,
        ],
    ),
    (
        Role::Rework,
        &[
            Action::Login,
            Action::StationCheck,
            Action::Rework,
            Action::Rma,
            Action::Scan,
            Action::Export,
        ],
    ),
    (
        Role::Rma,
        &[
            Action::Login,
            Action::StationCheck,
            Action::Rma,
            Action::Rework,
            Action::Scan,
            Action::Export,
        ],
    ),
    (
        Role::Pack,
        &[
            Action::Login,
            Action::StationCheck,
            Action::Export,
            Action::Upgrade,
            Action::Label,
        ],
    ),
];

pub(crate) fn rr3_role_permits(role: &str, action: &str) -> bool {
    let Ok(role) = serde_json::from_value::<Role>(json!(role)) else {
        return false;
    };
    let Ok(action) = serde_json::from_value::<Action>(json!(action)) else {
        return false;
    };
    rr3_role_allow(role).contains(&action)
}

fn rr3_role_allow(role: Role) -> &'static [Action] {
    ROLE_ALLOWS
        .iter()
        .find(|(r, _)| *r == role)
        .map(|(_, acts)| *acts)
        .unwrap_or(&[])
}

fn rr3_audit_consistent(ev: &AuditEv) -> bool {
    matches!(ev.result, Decision::Deny) | rr3_role_allow(ev.role).contains(&ev.action)
}

fn rr3_audit_line(line: &str) -> Result<AuditEv, Rr3Err> {
    let Ok(ev) = serde_json::from_str::<AuditEv>(line) else {
        return Err(rr3_err("config", "审计台账行解析失败"));
    };
    if !rr3_audit_consistent(&ev) {
        return Err(rr3_err("config", "审计台账与权限矩阵矛盾"));
    }
    if rr3_audit_ok(&ev) {
        Ok(ev)
    } else {
        Err(rr3_err("config", "审计台账事件约束非法"))
    }
}

fn rr3_audit_verify(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(ledger) = rr3_req(rest, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let _lk = crate::fleet::rr3_ledger_lock(ledger)?;
    let text = crate::args::rr3_read_text(ledger)
        .map_err(|e| rr3_err("io", format!("读取审计台账失败 {ledger}: {e}")))?;
    let evs: Vec<AuditEv> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| {
            rr3_audit_line(line)
                .map_err(|e| rr3_err("config", format!("审计台账第 {} 行: {}", i + 1, e.msg)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if evs.is_empty() {
        return Err(rr3_err("config", "审计台账为空"));
    }
    let total = evs.len() as u64;
    let deny = evs
        .iter()
        .filter(|ev| matches!(ev.result, Decision::Deny))
        .count() as u64;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({
            "ok": true, "command": "audit",
            "total": total, "allow": total - deny, "deny": deny,
        })
        .to_string()
    } else {
        format!(
            "审计台账 PASS: total={total} allow={} deny={deny}",
            total - deny
        )
    })
}

fn rr3_audit_permit(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(role_s) = rr3_req(rest, "--role") else {
        return Err(rr3_err("usage", "缺少 --role"));
    };
    let Some(action_s) = rr3_req(rest, "--action") else {
        return Err(rr3_err("usage", "缺少 --action"));
    };
    let Ok(role) = serde_json::from_value::<Role>(json!(role_s)) else {
        return Err(rr3_err("usage", format!("未知审计角色: {role_s}")));
    };
    let Ok(action) = serde_json::from_value::<Action>(json!(action_s)) else {
        return Err(rr3_err("usage", format!("未知审计动作: {action_s}")));
    };
    let allowed = rr3_role_allow(role).contains(&action);
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "allowed": allowed, "role": role, "action": action}).to_string()
    } else if allowed {
        format!("权限判定 PASS: role={role_s} action={action_s} allow")
    } else {
        format!("权限判定 PASS: role={role_s} action={action_s} deny")
    })
}

/// `audit check/add/permit`（S48-5）
type AuditCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_audit_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, AuditCmd); 4] = [
        ("check", rr3_audit_check),
        ("add", rr3_audit_add),
        ("permit", rr3_audit_permit),
        ("verify", rr3_audit_verify),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "audit 仅支持 check/add/permit/verify"));
    };
    run(&argv[2..])
}
