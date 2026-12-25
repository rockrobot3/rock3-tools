// SPDX-License-Identifier: Apache-2.0
//! 分阶段升级计划校验：与 `prod/upgrade.schema.json` 同源，预检/健康门/回滚/步骤逐项把关。

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, rr3_ts, Rr3Err};
use crate::rma_rec::rr3_id_ok;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Canary,
    Batch,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

fn rr3_step_time_ok(s: &Step) -> bool {
    let pair_ok = s.started_unix.zip(s.ended_unix).is_none_or(|(a, b)| b >= a);
    let shape_ok = match s.status {
        StepStatus::Pending => s.started_unix.is_none() & s.ended_unix.is_none(),
        StepStatus::Running | StepStatus::Paused => {
            s.started_unix.is_some() & s.ended_unix.is_none()
        }
        StepStatus::Passed | StepStatus::RolledBack => {
            s.ended_unix.is_none_or(|_| s.started_unix.is_some())
        }
    };
    pair_ok & shape_ok
}

fn rr3_step_ok(s: &Step) -> bool {
    let note_ok = s.note.as_ref().is_none_or(|n| n.chars().count() <= 128);
    [
        s.devices >= 1,
        s.failures <= s.devices,
        note_ok,
        rr3_step_time_ok(s),
    ]
    .into_iter()
    .all(|ok| ok)
}

fn rr3_plan_steps(p: &Plan) -> bool {
    let mut seen = std::collections::HashSet::new();
    let uniq = p.steps.iter().all(|s| seen.insert(s.stage as u8));
    let order = p
        .steps
        .iter()
        .all(|s| (s.status == StepStatus::Pending) | rr3_stage_ready(p, s.stage));
    [
        !p.steps.is_empty(),
        uniq,
        order,
        p.steps.iter().all(rr3_step_ok),
    ]
    .into_iter()
    .all(|ok| ok)
}

fn rr3_upg_load(file: &str) -> Result<Plan, Rr3Err> {
    let text = crate::args::rr3_read_text(file)
        .map_err(|e| rr3_err("io", format!("读取升级计划失败 {file}: {e}")))?;
    let plan: Plan = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("升级计划解析失败: {e}")))?;
    let groups = [
        (rr3_plan_ok(&plan), "字段/形制"),
        (rr3_plan_pre(&plan), "预检"),
        (rr3_plan_gate(&plan), "健康门/回滚"),
        (rr3_plan_steps(&plan), "步骤"),
    ];
    if let Some((_, what)) = groups.iter().find(|(ok, _)| !*ok) {
        return Err(rr3_err("config", format!("升级计划{what}约束非法")));
    }
    Ok(plan)
}

fn rr3_upg_save(file: &str, plan: &Plan) -> Result<(), Rr3Err> {
    let Ok(body) = serde_json::to_string_pretty(plan) else {
        return Err(rr3_err("config", "升级计划序列化失败"));
    };
    crate::fleet::rr3_write_atomic(file, &body)
}

fn rr3_step_parse(rest: &[String]) -> Result<(&str, Stage, StepStatus, u64), Rr3Err> {
    let Some(file) = rr3_req(rest, "--plan") else {
        return Err(rr3_err("usage", "缺少 --plan"));
    };
    let Some(stage_s) = rr3_req(rest, "--stage") else {
        return Err(rr3_err("usage", "缺少 --stage"));
    };
    let Some(status_s) = rr3_req(rest, "--status") else {
        return Err(rr3_err("usage", "缺少 --status"));
    };
    let Some(fail_s) = rr3_req(rest, "--failures") else {
        return Err(rr3_err("usage", "缺少 --failures"));
    };
    let Ok(failures) = fail_s.parse::<u64>() else {
        return Err(rr3_err("usage", format!("--failures 非法: {fail_s}")));
    };
    let Ok(stage) = serde_json::from_value::<Stage>(json!(stage_s)) else {
        return Err(rr3_err("usage", format!("未知升级阶段: {stage_s}")));
    };
    let Ok(status) = serde_json::from_value::<StepStatus>(json!(status_s)) else {
        return Err(rr3_err("usage", format!("未知步骤状态: {status_s}")));
    };
    Ok((file, stage, status, failures))
}

const RR3_STAGES: [Stage; 3] = [Stage::Canary, Stage::Batch, Stage::Full];

fn rr3_stage_pos(stage: Stage) -> usize {
    RR3_STAGES.iter().position(|s| *s == stage).unwrap_or(0)
}

fn rr3_stage_ready(plan: &Plan, stage: Stage) -> bool {
    let pos = rr3_stage_pos(stage);
    plan.steps
        .iter()
        .filter(|s| rr3_stage_pos(s.stage) < pos)
        .all(|s| s.status == StepStatus::Passed)
}

fn rr3_step_block(
    plan: &Plan,
    stage: Stage,
    status: StepStatus,
    failures: u64,
) -> Option<&'static str> {
    let adv = matches!(status, StepStatus::Running | StepStatus::Passed);
    let passed = plan
        .steps
        .iter()
        .any(|s| (s.stage == stage) & (s.status == StepStatus::Passed));
    if passed & !matches!(status, StepStatus::Passed | StepStatus::RolledBack) {
        return Some("已通过步骤不得回退为未通过状态（仅可标记 rolled_back）");
    }
    if adv & (failures > plan.rollback.max_failures) {
        return Some("失败数超过回滚阈值，不得推进");
    }
    if adv & !rr3_stage_ready(plan, stage) {
        return Some("前置阶段未全部 passed，禁止推进");
    }
    None
}

fn rr3_step_apply(
    plan: &mut Plan,
    stage: Stage,
    status: StepStatus,
    failures: u64,
) -> Result<(), Rr3Err> {
    if let Some(msg) = rr3_step_block(plan, stage, status, failures) {
        return Err(rr3_err("config", msg));
    }
    let Some(step) = plan.steps.iter_mut().find(|s| s.stage == stage) else {
        return Err(rr3_err("config", "升级计划缺少对应阶段步骤"));
    };
    let now = rr3_ts()?;
    let old_end = step.ended_unix;
    let old_start = step.started_unix;
    let same = step.status == status;
    step.status = status;
    step.failures = failures;
    let ended = matches!(status, StepStatus::Passed | StepStatus::RolledBack);
    let keep_end = ended & same;
    step.ended_unix = ended.then(|| old_end.filter(|_| keep_end).unwrap_or(now));
    step.started_unix = (status != StepStatus::Pending).then(|| old_start.unwrap_or(now));
    let ok = rr3_step_ok(step);
    if !ok || !rr3_plan_steps(plan) {
        return Err(rr3_err("config", "升级步骤字段/阶段顺序约束非法"));
    }
    Ok(())
}

fn rr3_upg_check(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = rr3_req(rest, "--plan") else {
        return Err(rr3_err("usage", "缺少 --plan"));
    };
    let plan = rr3_upg_load(file)?;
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

fn rr3_upg_step(rest: &[String]) -> Result<String, Rr3Err> {
    let (file, stage, status, failures) = rr3_step_parse(rest)?;
    let _lk = crate::fleet::rr3_ledger_lock(file)?;
    let mut plan = rr3_upg_load(file)?;
    rr3_step_apply(&mut plan, stage, status, failures)?;
    rr3_upg_save(file, &plan)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "upgrade", "plan": plan}).to_string()
    } else {
        format!(
            "升级步骤 PASS: id={} steps={}",
            plan.plan_id,
            plan.steps.len()
        )
    })
}

/// `upgrade check --plan <upgrade.json> [--json]` / `upgrade step ...`（S48-2）
type UpgCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_upgrade_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, UpgCmd); 2] = [("check", rr3_upg_check), ("step", rr3_upg_step)];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", "upgrade 仅支持 check/step"));
    };
    run(&argv[2..])
}
