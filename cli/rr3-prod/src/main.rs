// SPDX-License-Identifier: Apache-2.0
//! rr3-prod —— 产线工位 CLI（S47-2）。
//!
//! 当前落点：工位配置按 `prod/station.schema.json` 口径校验；扫码动作先校验
//! 站点允许动作，再追加本地 JSONL 缓存（离线可用、逐行原子追加）。错误码
//! 2 = 用法/契约拒绝，1 = 文件 IO 失败，0 = 成功。

mod aging;
mod args;
mod audit;
mod backup;
mod batch;
mod cohort;
mod factory;
mod fleet;
mod label;
mod pack;
mod provision;
mod record;
mod rma;
mod rma_rec;
mod scan;
mod station;
mod stats;
mod unit;
mod upgrade;
mod usage;

#[cfg(test)]
mod tests;

use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match args::rr3_dispatch(&argv) {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rr3-prod: {} ({})", e.msg, e.code);
            ExitCode::from(if e.code == "io" { 1 } else { 2 })
        }
    }
}
