// SPDX-License-Identifier: Apache-2.0
//! 批量产线状态机：计划初始化、领取待做、结果回写与断点续做（S47-2）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::fleet::rr3_write_atomic;
use crate::scan::rr3_sn_ok;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Pending,
    Running,
    Passed,
    Failed,
    Quarantined,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchItem {
    pub sn: String,
    pub status: ItemStatus,
    pub attempts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchDoc {
    pub schema: String,
    pub items: Vec<BatchItem>,
}

struct BatchLock(PathBuf);

impl Drop for BatchLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn rr3_batch_ok(doc: &BatchDoc) -> bool {
    let mut seen = HashSet::new();
    let items_ok = doc
        .items
        .iter()
        .all(|it| rr3_sn_ok(&it.sn) & seen.insert(it.sn.as_str()) & (it.attempts <= 3));
    (doc.schema == "rock3.batch.v1") & items_ok & !doc.items.is_empty()
}

fn rr3_batch_load(path: &str) -> Result<BatchDoc, Rr3Err> {
    let text = crate::args::rr3_read_text(path)
        .map_err(|e| rr3_err("io", format!("读取批量状态失败 {path}: {e}")))?;
    let doc: BatchDoc = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("批量状态解析失败: {e}")))?;
    let ok = rr3_batch_ok(&doc);
    ok.then_some(doc)
        .ok_or_else(|| rr3_err("config", "批量状态字段/约束非法"))
}

fn rr3_batch_save(path: &str, doc: &BatchDoc) -> Result<(), Rr3Err> {
    let Ok(text) = serde_json::to_string_pretty(doc) else {
        return Err(rr3_err("config", "批量状态序列化失败"));
    };
    rr3_write_atomic(path, &format!("{text}\n"))
}

fn rr3_batch_lock(state: &str) -> Result<BatchLock, Rr3Err> {
    let path = format!("{state}.lock");
    let parent = Path::new(&path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty());
    let made = parent.map(std::fs::create_dir_all).transpose();
    let Ok(_) = made.as_ref() else {
        let why = made.err().map(|e| e.to_string()).unwrap_or_default();
        return Err(rr3_err("io", format!("创建批量锁目录失败 {state}: {why}")));
    };
    let mut last = String::new();
    for _ in 0..5 {
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        let Ok(_f) = opened.as_ref() else {
            let err = opened.err();
            let busy = err
                .as_ref()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists);
            let why = err.map(|e| e.to_string()).unwrap_or_default();
            if !busy {
                return Err(rr3_err("io", format!("创建批量锁失败 {path}: {why}")));
            }
            last = why;
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        return Ok(BatchLock(PathBuf::from(path)));
    }
    Err(rr3_err(
        "io",
        format!("批量状态被占用（锁未释放）{path}: {last}"),
    ))
}

fn rr3_batch_reply(rest: &[String], doc: &BatchDoc, label: &str) -> String {
    if rest.iter().any(|a| a == "--json") {
        doc_json(doc)
    } else {
        format!("{label}: items={}", doc.items.len())
    }
}

fn doc_json(doc: &BatchDoc) -> String {
    json!({"ok": true, "command": "batch", "batch": doc}).to_string()
}

fn rr3_batch_init(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(plan) = rr3_req(rest, "--plan") else {
        return Err(rr3_err("usage", "缺少 --plan"));
    };
    let Some(state) = rr3_req(rest, "--state") else {
        return Err(rr3_err("usage", "缺少 --state"));
    };
    let _lock = rr3_batch_lock(state)?;
    let Some(()) = (!Path::new(state).exists()).then_some(()) else {
        return Err(rr3_err("usage", "批量状态已存在，拒绝覆盖"));
    };
    let Ok(text) = crate::args::rr3_read_text(plan) else {
        return Err(rr3_err("io", format!("读取批量计划失败 {plan}")));
    };
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for sn in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some(()) = rr3_sn_ok(sn).then_some(()) else {
            return Err(rr3_err("config", "批量计划含非法 SN"));
        };
        let Some(()) = seen.insert(sn.to_string()).then_some(()) else {
            return Err(rr3_err("config", "批量计划含重复 SN"));
        };
        items.push(BatchItem {
            sn: sn.to_string(),
            status: ItemStatus::Pending,
            attempts: 0,
            note: None,
        });
    }
    let Some(()) = (!items.is_empty()).then_some(()) else {
        return Err(rr3_err("config", "批量计划为空"));
    };
    let doc = BatchDoc {
        schema: "rock3.batch.v1".into(),
        items,
    };
    rr3_batch_save(state, &doc)?;
    Ok(rr3_batch_reply(rest, &doc, "批量初始化 PASS"))
}

fn rr3_batch_next(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(state) = rr3_req(rest, "--state") else {
        return Err(rr3_err("usage", "缺少 --state"));
    };
    let _lock = rr3_batch_lock(state)?;
    let mut doc = rr3_batch_load(state)?;
    let Some(it) = doc
        .items
        .iter_mut()
        .find(|i| i.status == ItemStatus::Pending)
    else {
        let running = doc
            .items
            .iter()
            .filter(|i| i.status == ItemStatus::Running)
            .count();
        if running > 0 {
            return Err(rr3_err(
                "usage",
                format!("批量存在 {running} 条运行中条目，须先 finish 回写（不得视为已完成）"),
            ));
        }
        return Ok(if rest.iter().any(|a| a == "--json") {
            json!({"ok": true, "command": "batch", "done": true}).to_string()
        } else {
            "批量任务无待做项".into()
        });
    };
    it.status = ItemStatus::Running;
    it.attempts = it.attempts.saturating_add(1);
    let sn = it.sn.clone();
    let attempts = it.attempts;
    rr3_batch_save(state, &doc)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "batch", "sn": sn, "attempts": attempts}).to_string()
    } else {
        format!("批量领取 PASS: sn={sn}")
    })
}

fn rr3_batch_fin(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(state) = rr3_req(rest, "--state") else {
        return Err(rr3_err("usage", "缺少 --state"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let Some(st) = rr3_req(rest, "--status") else {
        return Err(rr3_err("usage", "缺少 --status"));
    };
    let table = [
        ("passed", ItemStatus::Passed),
        ("failed", ItemStatus::Failed),
        ("quarantined", ItemStatus::Quarantined),
    ];
    let Some(status) = table.iter().find(|(name, _)| *name == st).map(|(_, s)| *s) else {
        return Err(rr3_err(
            "usage",
            "batch finish 仅支持 passed/failed/quarantined",
        ));
    };
    let _lock = rr3_batch_lock(state)?;
    let mut doc = rr3_batch_load(state)?;
    let Some(it) = doc.items.iter_mut().find(|i| i.sn == sn) else {
        return Err(rr3_err("usage", "批量状态无此 SN"));
    };
    let Some(()) = (it.status == ItemStatus::Running).then_some(()) else {
        return Err(rr3_err("usage", "仅允许回写运行中的条目"));
    };
    it.status = status;
    it.note = rr3_req(rest, "--note").map(str::to_string);
    rr3_batch_save(state, &doc)?;
    Ok(rr3_batch_reply(rest, &doc, "批量回写 PASS"))
}

fn rr3_batch_retry(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(state) = rr3_req(rest, "--state") else {
        return Err(rr3_err("usage", "缺少 --state"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let _lock = rr3_batch_lock(state)?;
    let mut doc = rr3_batch_load(state)?;
    let Some(it) = doc.items.iter_mut().find(|i| i.sn == sn) else {
        return Err(rr3_err("usage", "批量状态无此 SN"));
    };
    let ok = (it.status == ItemStatus::Failed) & (it.attempts < 3);
    let Some(()) = ok.then_some(()) else {
        return Err(rr3_err(
            "usage",
            "仅失败且尝试次数小于 3 的条目可重试（隔离条目须返修复测）",
        ));
    };
    it.status = ItemStatus::Pending;
    it.note = None;
    rr3_batch_save(state, &doc)?;
    Ok(rr3_batch_reply(rest, &doc, "批量重试 PASS"))
}

fn rr3_batch_summary(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(state) = rr3_req(rest, "--state") else {
        return Err(rr3_err("usage", "缺少 --state"));
    };
    let doc = rr3_batch_load(state)?;
    let count = |st: ItemStatus| doc.items.iter().filter(|i| i.status == st).count() as u64;
    let total = doc.items.len() as u64;
    let pending = count(ItemStatus::Pending);
    let running = count(ItemStatus::Running);
    let passed = count(ItemStatus::Passed);
    let failed = count(ItemStatus::Failed);
    let quar = count(ItemStatus::Quarantined);
    let done = passed + failed + quar;
    let retried = doc.items.iter().filter(|i| i.attempts > 1).count() as u64;
    let retry_bp = retried * 10000 / total;
    let quar_bp = quar * 10000 / total;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({
            "ok": true, "command": "batch", "total": total,
            "pending": pending, "running": running, "passed": passed,
            "failed": failed, "quarantined": quar, "done": done,
            "retried": retried, "retry_rate_bp": retry_bp, "quarantine_rate_bp": quar_bp,
        })
        .to_string()
    } else {
        format!(
            "批量汇总 PASS: total={total} pending={pending} running={running} passed={passed} failed={failed} quarantined={quar} retried={retried} retry_rate_bp={retry_bp} quarantine_rate_bp={quar_bp}"
        )
    })
}

type BatchCmd = fn(&[String]) -> Result<String, Rr3Err>;

/// `batch init/next/finish/retry/summary`（S47-2 批量与续做）
pub fn rr3_batch_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, BatchCmd); 5] = [
        ("init", rr3_batch_init),
        ("next", rr3_batch_next),
        ("finish", rr3_batch_fin),
        ("retry", rr3_batch_retry),
        ("summary", rr3_batch_summary),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err(
            "usage",
            "batch 仅支持 init/next/finish/retry/summary",
        ));
    };
    run(&argv[2..])
}
