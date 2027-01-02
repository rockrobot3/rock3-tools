// SPDX-License-Identifier: Apache-2.0
//! `--hold-ms` 稳态段：`rr3-ctl health` 逐拍聚合 + 收尾一次 `rr3-ctl status`
//! （纯逻辑，单测可钉）。
//!
//! 判据（实时性基线与阻塞面的操作口径，不做"看起来在测"的阈值游戏）：四个产品模块在
//! 每拍都在表内（观察者是夹具，跳过不计）；末拍全部 `running`（保持期间掉线/重启即
//! 失败）；各模块 `since_beat_ms` 与 `beat_peak_ms` 峰值不触自己的 `watchdog_ms`（触线
//! = 判活输入已到边缘，rrd 下一轮就可能收尸）且 `fan_dropped` 为 0（丢帧点名到具体模块，
//! 便于直接查它的读循环）；收尾 `rr3-ctl status` 的三个单调计数为 0——`fan_dropped`
//! （广播积压丢帧）、`fan_write_timeout`（对端 5s 不收）与 `log_write slow`（单次落盘
//! ≥50ms），单调计数收尾为 0 即证明全程未发生；同时把 `log_sink_max_us` 原样入报告。
//!
//! 报告给出每模块峰值与心跳/看门狗配置、以及全局阻塞面读数，数值归 CI/本机回执，不在此
//! 设"良好/不良"档位——档位需要跨环境基线，先收数。
//!
//! 批768：收尾 status 的 `beat_rejected`（拒心跳累计）只**入报告**、暂不设零门——
//! 先把健康基线采出来（判据同"先收数"纪律），有基线后再决定是否进零判据。

use std::collections::BTreeMap;

use crate::drill::{RR3_SIM_MODULE_A, RR3_SIM_MODULE_B, RR3_SIM_MODULE_BRAIN};
use crate::proc_res::Rr3ResSnap;

use super::{RR3_CHAIN_TICK_MS, RR3_SIM_MODULE_ACT};

mod tail;
use tail::rr3_steady_row;

/// 稳态判据覆盖的产品模块（与 `rr3_chain_mods_up` 的等待集合同源）。
pub(crate) const RR3_STEADY_MODS: [&str; 4] = [
    RR3_SIM_MODULE_A,
    RR3_SIM_MODULE_B,
    RR3_SIM_MODULE_BRAIN,
    RR3_SIM_MODULE_ACT,
];

/// 单模块聚合：心跳间隔峰值（点读 + 续命拍峰值）、冷启动基线、配置心跳/看门狗、末拍相位。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Rr3SteadyMod {
    pub(crate) max_since_ms: u64,
    pub(crate) max_peak_ms: u64,
    /// 注册完成距 daemon 起点的毫秒数（`?` = 基准未定格）
    pub(crate) boot_ms: Option<u64>,
    pub(crate) heartbeat_ms: u64,
    pub(crate) watchdog_ms: u64,
    pub(crate) phase: String,
    /// 该模块广播积压丢帧累计（health 表 FAN_DROP 列；慢消费者点名）
    pub(crate) fan_dropped: u64,
}

/// 全段聚合：采样拍数与逐模块统计 + 收尾 status 的全局阻塞面读数。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Rr3SteadyAgg {
    pub(crate) samples: u32,
    pub(crate) mods: BTreeMap<String, Rr3SteadyMod>,
    /// 广播积压丢帧总数（单调；None = 未采到 status）
    pub(crate) fan_dropped: Option<u64>,
    /// 写超时累计（单调；None = 未采到 status）
    pub(crate) fan_wr_timeout: Option<u64>,
    /// 单次落盘 ≥50ms 的次数（单调）
    pub(crate) log_slow: Option<u64>,
    /// 单次落盘耗时峰值（us，全程）
    pub(crate) log_max_us: Option<u64>,
    /// 拒心跳累计（单调；None = 未采到——只入报告，暂不设门，批768）
    pub(crate) beat_rejected: Option<u64>,
    /// 冷启动基线峰值（ms；全模块 `?` 时 None）
    pub(crate) max_boot_ms: Option<u64>,
    /// 进程树资源峰值（F2：RSS/线程/fd；采样次数 0 时摘要渲染 `?`）
    pub(crate) res: Rr3ResSnap,
    pub(crate) res_samples: u32,
}

impl Rr3SteadyAgg {
    /// 喂一拍 `rr3-ctl health` 表（表头与观察者行跳过；多余列向后兼容）。
    pub(crate) fn rr3_steady_feed(&mut self, table: &str) -> Result<(), String> {
        self.samples += 1;
        let mut rows = 0u32;
        for line in table.lines() {
            let Some(r) = rr3_steady_row(line)? else {
                continue;
            };
            let e = self.mods.entry(r.name).or_default();
            e.max_since_ms = e.max_since_ms.max(r.since_ms);
            e.max_peak_ms = e.max_peak_ms.max(r.peak_ms);
            e.heartbeat_ms = r.heartbeat_ms;
            e.watchdog_ms = r.watchdog_ms;
            e.phase = r.phase;
            e.fan_dropped = e.fan_dropped.max(r.fan_dropped);
            if let Some(b) = r.boot_ms {
                self.max_boot_ms = Some(self.max_boot_ms.unwrap_or(0).max(b));
            }
            rows += 1;
        }
        if rows == 0 {
            return Err("health 表没有任何模块行（rrd 在跑吗？）".to_string());
        }
        Ok(())
    }

    /// 喂一拍进程树资源快照（F2）：逐项取峰值，采样次数单独记（未见采样不冒充 0）。
    pub(crate) fn rr3_steady_feed_res(&mut self, snap: Rr3ResSnap) {
        self.res_samples += 1;
        self.res.rr3_merge(snap);
    }

    /// 稳态判据：四模块在表、末拍 running、两路峰值不触看门狗、无模块级丢帧、
    /// 全局阻塞面为零。
    pub(crate) fn rr3_steady_check(&self) -> Result<(), String> {
        let mut drops: Vec<String> = Vec::new();
        for m in RR3_STEADY_MODS {
            let Some(e) = self.mods.get(m) else {
                return Err(format!("稳态段缺模块 {m}（保持期间未注册或已退场）"));
            };
            let dropped = rr3_steady_mod_check(m, e)?;
            if dropped > 0 {
                drops.push(format!("{m}={dropped}"));
            }
        }
        if !drops.is_empty() {
            return Err(format!(
                "稳态段模块级丢帧：{}（该模块读速跟不上广播积压；查其读循环与订阅面）",
                drops.join(" ")
            ));
        }
        let (Some(fd), Some(wr), Some(slow)) =
            (self.fan_dropped, self.fan_wr_timeout, self.log_slow)
        else {
            return Err("稳态段未采到 status 阻塞面（判据缺失，不放行）".to_string());
        };
        if (fd == 0) & (wr == 0) & (slow == 0) {
            return Ok(());
        }
        Err(format!(
            "稳态阻塞面非零：fan_dropped={fd} fan_write_timeout={wr} log_sink_slow={slow}\
             （积压丢帧 / 对端不收 / 单次落盘 ≥50ms；按订阅者积压与磁盘抖动两条线归因）"
        ))
    }

    /// 报告文本（模块名字典序；列宽固定，便于回执对读）。
    pub(crate) fn rr3_steady_text(&self, hold_ms: u64) -> String {
        let mut out = format!("稳态段：hold {hold_ms}ms，采样 {} 拍\n", self.samples);
        out.push_str("模块  最大 since_beat(ms)  续命峰值(ms)  心跳(ms)  看门狗(ms)  丢帧  末拍\n");
        for (name, e) in &self.mods {
            out.push_str(&format!(
                "{name}  {}  {}  {}  {}  {}  {}\n",
                e.max_since_ms,
                e.max_peak_ms,
                e.heartbeat_ms,
                e.watchdog_ms,
                e.fan_dropped,
                e.phase
            ));
        }
        out.push_str(&format!(
            "阻塞面：fan_dropped={} fan_write_timeout={} log_sink_slow={} log_sink_max_us={} beat_rejected={}\n",
            rr3_steady_opt(self.fan_dropped),
            rr3_steady_opt(self.fan_wr_timeout),
            rr3_steady_opt(self.log_slow),
            rr3_steady_opt(self.log_max_us),
            rr3_steady_opt(self.beat_rejected)
        ));
        out.push_str(&format!("稳态摘要：{}\n", self.rr3_steady_summary()));
        out
    }

    /// CI 可读摘要（单行，机器可 grep）：`sim-chain.sh` 把它打成 check-run
    /// annotation——job 日志匿名 403，注解是唯一无需凭据的取数通道。
    pub(crate) fn rr3_steady_summary(&self) -> String {
        let mut since = 0u64;
        let mut peak = 0u64;
        let mut wd = u64::MAX;
        for e in self.mods.values() {
            since = since.max(e.max_since_ms);
            peak = peak.max(e.max_peak_ms);
            wd = wd.min(e.watchdog_ms);
        }
        format!(
            "tick={}ms since_max={since}ms peak_max={peak}ms wd_min={}ms fd={} wr={} slow={} log_max_us={} br={} boot_max={} rss_kb={} threads={} fds={}",
            RR3_CHAIN_TICK_MS,
            if wd == u64::MAX { 0 } else { wd },
            rr3_steady_opt(self.fan_dropped),
            rr3_steady_opt(self.fan_wr_timeout),
            rr3_steady_opt(self.log_slow),
            rr3_steady_opt(self.log_max_us),
            rr3_steady_opt(self.beat_rejected),
            rr3_steady_opt(self.max_boot_ms),
            rr3_res_str(self.res_samples, self.res.rss_kb),
            rr3_res_str(self.res_samples, self.res.threads),
            rr3_res_str(self.res_samples, self.res.fds),
        )
    }
}

/// 资源读数渲染：未采到样本显式 `?`（不拿 0 冒充健康读数）。
fn rr3_res_str(samples: u32, v: u64) -> String {
    if samples == 0 {
        "?".to_string()
    } else {
        v.to_string()
    }
}

/// 单模块稳态判据：末拍 running、两路间隔峰值不触看门狗；回包该模块丢帧数。
fn rr3_steady_mod_check(m: &str, e: &Rr3SteadyMod) -> Result<u64, String> {
    if e.phase != "running" {
        return Err(format!("稳态段末拍 {m} 不在 running: {}", e.phase));
    }
    if e.max_since_ms > e.watchdog_ms {
        return Err(format!(
            "{m} 心跳间隔峰值 {}ms 触看门狗 {}ms（保持期间掉拍）",
            e.max_since_ms, e.watchdog_ms
        ));
    }
    if e.max_peak_ms > e.watchdog_ms {
        return Err(format!(
            "{m} 续命拍间隔峰值 {}ms 触看门狗 {}ms（稳态长尾越界）",
            e.max_peak_ms, e.watchdog_ms
        ));
    }
    Ok(e.fan_dropped)
}

/// 未采到的读数渲染为 `?`（不拿 0 冒充）。
fn rr3_steady_opt(v: Option<u64>) -> String {
    v.map_or("?".to_string(), |n| n.to_string())
}
