// SPDX-License-Identifier: Apache-2.0
//! 分阶段升级计划校验：与 `prod/upgrade.schema.json` 同源，预检/健康门/回滚/步骤逐项把关。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::rma::rr3_id_ok;
use crate::unit::{rr3_sha_ok, rr3_ver_ok};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preflight {
    pub backup_config: bool,
    pub backup_calibration: bool,
    pub verify_manifest: bool,
    pub verify_signature: bool,
    pub min_free_bytes: u64,
    pub power_ok: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealthGate {
    pub boot_timeout_s: u64,
    pub service_ok: bool,
    pub error_budget: u64,
    pub self_check: bool,
    pub smoke: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rollback {
    pub auto_pause: bool,
    pub auto_rollback: bool,
    pub max_failures: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Canary,
    Batch,
    Full,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Running,
    Passed,
    Paused,
    RolledBack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub stage: Stage,
    pub devices: u64,
    pub status: StepStatus,
    pub failures: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_unix: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_unix: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: String,
    pub plan_id: String,
    pub cohort_digest: String,
    pub target_version: String,
    pub manifest_digest: String,
    pub signature_ref: String,
    pub preflight: Preflight,
    pub health_gate: HealthGate,
    pub rollback: Rollback,
    pub steps: Vec<Step>,
}

fn rr3_plan_ok(p: &Plan) -> bool {
    [
        p.schema == "rock3.upgrade.v1",
        rr3_id_ok(&p.plan_id),
        rr3_ver_ok(&p.target_version),
        rr3_sha_ok(&p.cohort_digest),
        rr3_sha_ok(&p.manifest_digest),
        rr3_sha_ok(&p.signature_ref),
    ]
    .into_iter()
    .all(|ok| ok)
}

fn rr3_plan_pre(p: &Plan) -> bool {
    let f = p.preflight;
    [
        f.backup_config,
        f.backup_calibration,
        f.verify_manifest,
        f.verify_signature,
        f.power_ok,
    ]
    .into_iter()
    .all(|ok| ok)
        && f.min_free_bytes >= 64 * 1024 * 1024
}

fn rr3_plan_gate(p: &Plan) -> bool {
    let g = p.health_gate;
    let r = p.rollback;
    [g.service_ok, g.self_check, g.smoke]
        .into_iter()
        .all(|ok| ok)
        && (1..=600).contains(&g.boot_timeout_s)
        && [r.auto_pause, r.auto_rollback].into_iter().all(|ok| ok)
}

fn rr3_step_ok(s: &Step) -> bool {
    let note_ok = s.note.as_ref().is_none_or(|n| n.chars().count() <= 128);
    let time_ok = s.started_unix.zip(s.ended_unix).is_none_or(|(a, b)| b >= a);
    [s.devices >= 1, s.failures <= s.devices, note_ok, time_ok]
        .into_iter()
        .all(|ok| ok)
}

fn rr3_plan_steps(p: &Plan) -> bool {
    !p.steps.is_empty() && p.steps.iter().all(rr3_step_ok)
}

/// `upgrade check --plan <upgrade.json> [--json]`（S48-2 升级前预检门）
pub fn rr3_upgrade_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("check") {
        return Err(rr3_err("usage", "upgrade 仅支持 check"));
    }
    let rest = &argv[2..];
    let Some(file) = rr3_req(rest, "--plan") else {
        return Err(rr3_err("usage", "缺少 --plan"));
    };
    let text = std::fs::read_to_string(file)
        .map_err(|e| rr3_err("io", format!("读取升级计划失败 {file}: {e}")))?;
    let plan: Plan = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("升级计划解析失败: {e}")))?;
    let valid = [
        rr3_plan_ok(&plan),
        rr3_plan_pre(&plan),
        rr3_plan_gate(&plan),
        rr3_plan_steps(&plan),
    ]
    .into_iter()
    .all(|ok| ok);
    if !valid {
        return Err(rr3_err("config", "升级计划字段/预检/健康门/步骤约束非法"));
    }
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "upgrade", "plan": plan}).to_string()
    } else {
        format!(
            "升级计划校验 PASS: id={} version={} steps={}",
            plan.plan_id,
            plan.target_version,
            plan.steps.len()
        )
    })
}
