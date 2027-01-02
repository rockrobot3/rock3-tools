// SPDX-License-Identifier: Apache-2.0
//! 云配置事务计划与回滚纯逻辑（自 `store.rs` 拆出）：键值抽象、写口→操作表、
//! 快照/顺序落写/中段失败逆序回滚；零平台依赖，宿主测试腿直接实跑
//! inherit/clear/rollback 正反例。

use super::fields::{
    Rr3CloudWrite, Rr3LlmMode, K_ASR_MODEL, K_BASE, K_KEY, K_LLM_BASE, K_LLM_KEY, K_LLM_MODEL,
    K_MODEL, K_TTS_BASE, K_TTS_KEY, K_VOICE, MAX_BASE, MAX_KEY,
};
use crate::log::rr3_warn;

/// 键值后端抽象：真板走 NVS，单测走内存注入失败。
pub(crate) trait Rr3Kv {
    fn rr3_get(&self, key: &str, max: usize) -> Option<String>;
    fn rr3_set(&mut self, key: &str, val: &str) -> Result<(), i32>;
    fn rr3_del(&mut self, key: &str) -> Result<(), i32>;
}

/// 事务操作：置键/删键（键名静态，值只在 RAM/落盘间流动）。
pub(crate) enum Rr3Op {
    Set(&'static str, String),
    Del(&'static str),
}

impl Rr3Op {
    fn rr3_key(&self) -> &'static str {
        match self {
            Rr3Op::Set(k, _) | Rr3Op::Del(k) => k,
        }
    }
}

/// 键值缓冲上界：key 类用 MAX_KEY，其余用 MAX_BASE。
fn rr3_key_max(key: &str) -> usize {
    if key.ends_with(".key") {
        MAX_KEY
    } else {
        MAX_BASE
    }
}

fn rr3_set_op(ops: &mut Vec<Rr3Op>, key: &'static str, val: &Option<String>) {
    if let Some(v) = val {
        ops.push(Rr3Op::Set(key, v.clone()));
    }
}

fn rr3_del_op(ops: &mut Vec<Rr3Op>, key: &'static str) {
    ops.push(Rr3Op::Del(key));
}

fn rr3_plan_tts(ops: &mut Vec<Rr3Op>, c: &Rr3CloudWrite) {
    rr3_set_op(ops, K_TTS_BASE, &c.base);
    rr3_set_op(ops, K_BASE, &c.base);
    for (k, v) in [
        (K_MODEL, &c.model),
        (K_VOICE, &c.voice),
        (K_ASR_MODEL, &c.asr_model),
        (K_LLM_MODEL, &c.llm_model),
    ] {
        rr3_set_op(ops, k, v);
    }
    rr3_set_op(ops, K_TTS_KEY, &c.key);
    rr3_set_op(ops, K_KEY, &c.key);
    if c.clear_tts_key {
        rr3_del_op(ops, K_TTS_KEY);
        rr3_del_op(ops, K_KEY);
    }
}

fn rr3_plan_llm(ops: &mut Vec<Rr3Op>, c: &Rr3CloudWrite) {
    match c.llm_mode {
        Some(Rr3LlmMode::Override) => rr3_set_op(ops, K_LLM_BASE, &c.llm_base),
        Some(Rr3LlmMode::Inherit) => rr3_del_op(ops, K_LLM_BASE),
        None => {}
    }
    rr3_set_op(ops, K_LLM_KEY, &c.llm_key);
    if c.clear_llm_key {
        rr3_del_op(ops, K_LLM_KEY);
    }
}

/// 写口 → 有序操作表：TTS/LLM 两段；模式/清除显式落定，缺席保留。
pub(crate) fn rr3_store_plan(c: &Rr3CloudWrite) -> Vec<Rr3Op> {
    let mut ops = Vec::new();
    rr3_plan_tts(&mut ops, c);
    rr3_plan_llm(&mut ops, c);
    ops
}

fn rr3_snapshot<T: Rr3Kv>(kv: &T, key: &str) -> Option<String> {
    kv.rr3_get(key, rr3_key_max(key))
}

fn rr3_rollback<T: Rr3Kv>(kv: &mut T, done: &[&Rr3Op], snap: &[(&'static str, Option<String>)]) {
    for op in done {
        let key = op.rr3_key();
        let prev = snap
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| v.clone());
        let r = match prev {
            Some(v) => kv.rr3_set(key, &v),
            None => kv.rr3_del(key),
        };
        if let Err(e) = r {
            rr3_warn("cloud", &format!("NVS 回滚 {key} 失败 err={e:#x}"));
        }
    }
}

fn rr3_snapshot_ops<T: Rr3Kv>(kv: &T, ops: &[Rr3Op]) -> Vec<(&'static str, Option<String>)> {
    let mut snap: Vec<(&'static str, Option<String>)> = Vec::new();
    for op in ops {
        let key = op.rr3_key();
        if !snap.iter().any(|(k, _)| *k == key) {
            snap.push((key, rr3_snapshot(kv, key)));
        }
    }
    snap
}

fn rr3_del_present<T: Rr3Kv>(
    kv: &mut T,
    key: &'static str,
    snap: &[(&'static str, Option<String>)],
) -> Result<(), i32> {
    let absent = snap
        .iter()
        .find(|(x, _)| x == &key)
        .is_some_and(|(_, v)| v.is_none());
    if absent {
        Ok(())
    } else {
        kv.rr3_del(key)
    }
}

fn rr3_apply_one<T: Rr3Kv>(
    kv: &mut T,
    op: &Rr3Op,
    snap: &[(&'static str, Option<String>)],
) -> Result<(), i32> {
    match op {
        Rr3Op::Set(k, v) => kv.rr3_set(k, v),
        Rr3Op::Del(k) => rr3_del_present(kv, k, snap),
    }
}

/// 事务落盘：先快照全部触达键，再顺序落写；中段失败对已写键逐个恢复快照值
/// （恢复动作幂等，正序遍历终态仍等于事务前）。
pub(crate) fn rr3_store_apply<T: Rr3Kv>(kv: &mut T, ops: &[Rr3Op]) -> Result<(), i32> {
    let snap = rr3_snapshot_ops(kv, ops);
    let mut done: Vec<&Rr3Op> = Vec::new();
    for op in ops {
        if let Err(e) = rr3_apply_one(kv, op, &snap) {
            rr3_rollback(kv, &done, &snap);
            return Err(e);
        }
        done.push(op);
    }
    Ok(())
}
