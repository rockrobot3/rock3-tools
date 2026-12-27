// SPDX-License-Identifier: Apache-2.0
//! 参数解析与命令分派：标志按 `--flag value` 取值，缺值即用法错误。

use serde_json::json;

use crate::scan;
use crate::station::{self, Station};

#[derive(Debug)]
pub struct Rr3Err {
    pub code: &'static str,
    pub msg: String,
}

pub fn rr3_err(code: &'static str, msg: impl Into<String>) -> Rr3Err {
    Rr3Err {
        code,
        msg: msg.into(),
    }
}

/// 子命令表分派（各子命令共用机制）：按 `argv[1]` 查表，命中后把剩余参数
/// `argv[2..]` 交给子命令；未命中回调用方给的 usage 文案。表与文案仍归各子命令。
pub fn rr3_sub_cmd<F>(argv: &[String], table: &[(&str, F)], usage: &str) -> Result<String, Rr3Err>
where
    F: Fn(&[String]) -> Result<String, Rr3Err>,
{
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err("usage", usage));
    };
    run(&argv[2..])
}

/// 当前 Unix 秒；时钟异常时回退 0（调用方按契约判非法）。
pub(crate) fn rr3_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 严格当前 Unix 秒；系统时钟早于纪元时按 `io` 拒绝。
pub(crate) fn rr3_ts() -> Result<u64, Rr3Err> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| rr3_err("io", "系统时间早于 UNIX 纪元"))
}

/// 取 `--flag` 后的值；缺值/空值/疑似下一开关回 None（调用方报用法错）。
pub(crate) fn rr3_req<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    argv.iter()
        .position(|a| a == flag)
        .and_then(|i| argv.get(i + 1))
        .filter(|v| !v.is_empty())
        .filter(|v| !v.starts_with("--"))
        .map(String::as_str)
}

const RR3_BOOL_FLAGS: [&str; 2] = ["--json", "--force"];
const RR3_FLAGS: [&str; 41] = [
    "--action",
    "--actor",
    "--audit",
    "--backup",
    "--batch",
    "--channel",
    "--code",
    "--config",
    "--confirm",
    "--date",
    "--failures",
    "--file",
    "--fleet",
    "--force",
    "--json",
    "--kind",
    "--ledger",
    "--limit",
    "--new-sn",
    "--note",
    "--operator",
    "--out",
    "--packing",
    "--plan",
    "--provisions",
    "--reason",
    "--records",
    "--result",
    "--rma-id",
    "--role",
    "--sku",
    "--sn",
    "--source",
    "--stage",
    "--state",
    "--station",
    "--status",
    "--target",
    "--target-per-hour",
    "--tests",
    "--ts",
];

/// 带子命令的命令词（`命令 子命令 --flag ...`；scan/stats/backup/restore 无子命令位）。
const RR3_SUBCMDS: [&str; 13] = [
    "station",
    "provision",
    "pack",
    "label",
    "test",
    "aging",
    "batch",
    "unit",
    "rma",
    "upgrade",
    "audit",
    "fleet",
    "cohort",
];

/// 单个开关位形制：返回占用 token 数（2 = 开关+取值，1 = 布尔开关）。
/// 非布尔 `--flag` 后必须跟非空且不以 `--` 开头的取值（含可选开关）。
fn rr3_flag_step(argv: &[String], i: usize) -> Result<usize, Rr3Err> {
    let a = argv[i].as_str();
    if !RR3_FLAGS.contains(&a) {
        return Err(rr3_err("usage", format!("未知开关 {a}")));
    }
    if RR3_BOOL_FLAGS.contains(&a) {
        return Ok(1);
    }
    let Some(v) = argv.get(i + 1) else {
        return Err(rr3_err("usage", format!("缺少 {a} 取值")));
    };
    if v.is_empty() || v.starts_with("--") {
        return Err(rr3_err("usage", format!("缺少 {a} 取值")));
    }
    Ok(2)
}

/// 入口形制门：未知开关即拒（拼错不得静默忽略，如 `--limti 5` 会全量导出）；
/// 位置参数只认命令位（argv[0]）与带子命令命令的子命令位（argv[1]），其余裸词
/// 一律拒——裸词被静默忽略等于命令语义被悄悄改写。
fn rr3_argv_ok(argv: &[String]) -> Result<(), Rr3Err> {
    if let Some(a) = rr3_dup_flag(argv) {
        return Err(rr3_err("usage", format!("开关重复 {a}")));
    }
    let sub = argv
        .first()
        .is_some_and(|c| RR3_SUBCMDS.contains(&c.as_str()));
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        if a.starts_with("--") {
            i += rr3_flag_step(argv, i)?;
            continue;
        }
        let pos_ok = (i == 0) | (sub & (i == 1));
        if !pos_ok {
            return Err(rr3_err(
                "usage",
                format!("多余位置参数 {a}（仅命令与子命令位可省 --）"),
            ));
        }
        i += 1;
    }
    Ok(())
}

/// 重复开关判据：`--sn A --sn B` 只会取首个值，静默忽略后者即歧义，入口即拒。
fn rr3_dup_flag(argv: &[String]) -> Option<&str> {
    let mut seen = std::collections::BTreeSet::new();
    argv.iter()
        .filter(|a| a.starts_with("--"))
        .find(|a| !seen.insert(a.as_str()))
        .map(String::as_str)
}

fn rr3_load(argv: &[String]) -> Result<Station, Rr3Err> {
    let Some(path) = rr3_req(argv, "--config") else {
        return Err(rr3_err("usage", "缺少 --config"));
    };
    let text =
        rr3_read_text(path).map_err(|e| rr3_err("io", format!("读取工位配置失败 {path}: {e}")))?;
    station::rr3_station_parse(&text)
}

/// 读文本前打开普通文件（单 fd 形制门）：unix 侧 `O_NOFOLLOW|O_NONBLOCK` 单次
/// open（符号链接 open 即 ELOOP、FIFO 不阻塞），随后用同一句柄 `fstat` 判普通
/// 文件再读——形制校验与读取共用一个 fd，无「先 symlink_metadata 再按路径读」
/// 的 TOCTOU 窗（条目1111 同族）。
pub(crate) fn rr3_read_text(path: &str) -> Result<String, std::io::Error> {
    use std::io::Read;
    let mut opt = std::fs::OpenOptions::new();
    opt.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut f = opt.open(path).map_err(|e| {
        std::io::Error::new(
            e.kind(),
            format!("{e}（路径不是普通文件或为符号链接时拒读，防读穿/FIFO/设备阻塞）"),
        )
    })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "不是普通文件或为符号链接（拒绝打开，防读穿/FIFO/设备阻塞）",
        ));
    }
    let mut text = String::new();
    f.read_to_string(&mut text)?;
    Ok(text)
}

fn rr3_station_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    if argv.get(1).map(String::as_str) != Some("check") {
        return Err(rr3_err("usage", "station 仅支持 check"));
    }
    let rest = &argv[2..];
    let st = rr3_load(rest)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({
            "ok": true, "command": "station", "schema": "rock3.station.v1",
            "station": st.id, "sku": st.sku, "channel": st.channel,
            "allowed_actions": st.actions, "test_limits_profile": st.limits,
            "network_policy": st.net, "role": st.role,
        })
        .to_string()
    } else {
        format!(
            "工位 PASS: station={} sku={} channel={} role={} actions={} limits={} net={}",
            st.id,
            st.sku,
            st.channel,
            st.role,
            st.actions.join(","),
            st.limits,
            st.net
        )
    })
}

fn rr3_stats_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    crate::stats::rr3_stats_cmd(&argv[1..])
}

fn rr3_backup_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    crate::backup::rr3_backup_cmd(&argv[1..])
}

fn rr3_restore_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    crate::backup::rr3_restore_cmd(&argv[1..])
}

fn rr3_scan_audit(
    path: &str,
    st: &Station,
    actor: &str,
    sn: &str,
    action: &str,
    res: &Result<String, Rr3Err>,
) -> Result<(), Rr3Err> {
    let result_s = if res.is_ok() { "allow" } else { "deny" };
    let reason = res
        .as_ref()
        .err()
        .map(|e| e.msg.chars().take(128).collect());
    let inp = crate::audit::AuditIn {
        actor,
        role: &st.role,
        action,
        target: sn,
        result: result_s,
        station: Some(&st.id),
        reason,
    };
    crate::audit::rr3_audit_emit(path, &inp)
}

fn rr3_scan_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let st = rr3_load(argv)?;
    let Some(sn) = rr3_req(argv, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let Some(action) = rr3_req(argv, "--action") else {
        return Err(rr3_err("usage", "缺少 --action"));
    };
    let Some(ledger) = rr3_req(argv, "--ledger") else {
        return Err(rr3_err("usage", "缺少 --ledger"));
    };
    let audit = rr3_req(argv, "--audit");
    let actor = rr3_req(argv, "--actor").unwrap_or(&st.id);
    let bad_actor = audit.is_some() & !crate::audit::rr3_actor_ok(actor);
    if bad_actor {
        return Err(rr3_err(
            "usage",
            format!("操作者标识非法（1-32 位字母数字._-）: {actor}"),
        ));
    }
    let res = scan::rr3_scan_append(&st, sn, action, ledger);
    let audited = audit.map(|path| rr3_scan_audit(path, &st, actor, sn, action, &res));
    let line = res?;
    let _ = audited.transpose()?;
    Ok(if argv.iter().any(|a| a == "--json") {
        format!("{{\"ok\":true,\"command\":\"scan\",\"event\":{line}}}")
    } else {
        format!(
            "扫码 PASS: station={} sn={sn} action={action} ledger={ledger}",
            st.id
        )
    })
}

type Rr3Cmd = fn(&[String]) -> Result<String, Rr3Err>;

/// 分派入口：`station check` / `scan` / `unit` / `rma` / `fleet` / `cohort`。
pub fn rr3_dispatch(argv: &[String]) -> Result<String, Rr3Err> {
    rr3_argv_ok(argv)?;
    let table: [(&str, Rr3Cmd); 17] = [
        ("station", rr3_station_cmd),
        ("provision", crate::provision::rr3_provision_cmd),
        ("pack", crate::pack::rr3_pack_cmd),
        ("label", crate::label::rr3_label_cmd),
        ("test", crate::factory::rr3_test_cmd),
        ("aging", crate::aging::rr3_aging_cmd),
        ("batch", crate::batch::rr3_batch_cmd),
        ("unit", crate::unit::rr3_unit_cmd),
        ("rma", crate::rma::rr3_rma_cmd),
        ("upgrade", crate::upgrade::rr3_upgrade_cmd),
        ("audit", crate::audit::rr3_audit_cmd),
        ("scan", rr3_scan_cmd),
        ("stats", rr3_stats_cmd),
        ("backup", rr3_backup_cmd),
        ("restore", rr3_restore_cmd),
        ("fleet", crate::fleet::rr3_fleet_cmd),
        ("cohort", crate::cohort::rr3_cohort_cmd),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.first().map(String::as_str))
    else {
        return Err(rr3_err(
            "usage",
            "用法: rr3-prod station check --config <工位配置.toml> [--json] | \
             rr3-prod provision check --file <provisioning.json> [--json] | \
             rr3-prod provision add --records <prov.jsonl> --file <provisioning.json> [--json] | \
             rr3-prod provision show --records <prov.jsonl> --sn <SN> [--json] | \
             rr3-prod provision export --records <prov.jsonl> --sn <SN> --out <cal.json> [--json] | \
             rr3-prod provision restore --backup <cal.json> --records <prov.jsonl> --sn <SN> [--json] | \
             rr3-prod pack list --provisions <prov.jsonl> --tests <tests.jsonl> --out <packing.json> [--json] | \
             rr3-prod pack scan --packing <packing.json> --sn <SN> --ledger <pack-scan.jsonl> [--json] | \
             rr3-prod label export --records <履历.jsonl> --out <labels.json> [--batch <批次>] [--date YYYY-MM-DD] [--json] | \
             rr3-prod test check --file <factory-test.json> [--json] | \
             rr3-prod test add --records <tests.jsonl> --file <factory-test.json> [--json] | \
             rr3-prod test yield --records <tests.jsonl> [--provisions <prov.jsonl>] [--json] | \
             rr3-prod aging check --file <aging.json> [--json] | \
             rr3-prod aging add --records <aging.jsonl> --file <aging.json> [--json] | \
             rr3-prod aging report --records <aging.jsonl> [--json] | \
             rr3-prod batch init --plan <sn.txt> --state <batch.json> [--json] | \
             rr3-prod batch next --state <batch.json> [--json] | \
             rr3-prod batch finish --state <batch.json> --sn <SN> --status <passed|failed|quarantined> [--note <备注>] [--json] | \
             rr3-prod batch retry --state <batch.json> --sn <SN> [--json] | \
             rr3-prod batch summary --state <batch.json> [--json] | \
             rr3-prod batch list --state <batch.json> [--status <st>] [--json] | \
             rr3-prod batch unlock --state <batch.json> --force --confirm <batch.json> [--json] | \
             rr3-prod scan --config <工位配置.toml> --sn <SN> --action <动作> --ledger <jsonl> [--audit <audit.jsonl>] [--actor <id>] [--json] | \
             rr3-prod stats --ledger <scan.jsonl> [--target-per-hour <N>] [--json] | \
             rr3-prod backup --source <ledger.jsonl> --out <backup.json> [--json] | \
             rr3-prod restore --backup <backup.json> --out <ledger.jsonl> [--json] | \
             rr3-prod unit check --file <unit.json> [--json] | \
             rr3-prod unit add --records <履历.jsonl> --file <unit.json> [--json] | \
             rr3-prod unit event --records <履历.jsonl> --sn <SN> --kind <kind> --station <id> --result <pass|fail|info> [--code <C>] [--note <N>] [--status <st>] [--ts <unix>] [--json] | \
             rr3-prod unit lookup --records <履历.jsonl> --sn <SN> [--json] | \
             rr3-prod rma check --file <rma.json> [--json] | \
             rr3-prod rma add --records <rma.jsonl> --rma-id <ID> --sn <SN> --reason <原因> --operator <操作员> [--json] | \
             rr3-prod rma show --records <rma.jsonl> --rma-id <ID> [--json] | \
             rr3-prod rma close --records <rma.jsonl> --rma-id <ID> --operator <操作员> --status <closed|scrapped> [--json] | \
             rr3-prod rma list --records <rma.jsonl> --sn <SN> [--json] | \
             rr3-prod rma swap --records <rma.jsonl> --rma-id <ID> --new-sn <SN> --operator <操作员> [--json] | \
             rr3-prod rma fault --records <rma.jsonl> --rma-id <ID> --code <故障码> --operator <操作员> [--json] | \
             rr3-prod upgrade check --plan <upgrade.json> [--json] | \
             rr3-prod upgrade step --plan <upgrade.json> --stage <canary|batch|full> --status <pending|running|passed|paused|rolled_back> --failures <N> [--json] | \
             rr3-prod audit check --file <event.json> [--json] | \
             rr3-prod audit add --ledger <audit.jsonl> --actor <操作者> --role <角色> --action <动作> --target <对象> --result <allow|deny> [--station <工位>] [--reason <原因>] [--json] | \
             rr3-prod audit permit --role <角色> --action <动作> [--json] | \
             rr3-prod audit verify --ledger <audit.jsonl> [--json] | \
             rr3-prod fleet export --records <履历.jsonl> --out <车队.json> [--json] | \
             rr3-prod cohort select --fleet <车队.json> --out <cohort.json> [--batch/--sku/--channel/--status/--limit] [--json]",
        ));
    };
    run(argv)
}
