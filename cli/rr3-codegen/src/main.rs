// SPDX-License-Identifier: Apache-2.0
//! 板侧常量表与探针帧布局生成器。
//!
//! 真值点 → 副本方向固定：契约/档案文件是唯一事实源，本生成器把消费方需要的常量写成
//! 生成文件；消费方只读生成物，不再手写第二份。判据 = 重跑生成器 `git diff` 为空
//! （门 ⑨-d，`ci/check.sh` 同批接线）。
//!
//! 生成物三份（各域一格，互不串读写）：`rock3-tools/firmware/esp32-periph-base/src/topics_gen.rs`
//! （主题串 + 表情白名单 ← rock3-contracts/messaging/topics.toml / face-expressions.toml）、
//! `rock3-tools/firmware/esp32-periph-base/src/audio_gen.rs`（音频上行主题，仅 esp32 消费）、
//! `rock3-tools/firmware/esp32-periph-base/src/axis_gen.rs`（轴行程常量表 ← rock3-hardware/machines/axis/
//! esp32-mini-*.toml）、`rock3-tools/probes/pi-periph-probe/envelope_gen.py`（A-IPC 帧头 magic/偏移/宽度 ←
//! rock3-contracts/wire/envelope.schema.json，探针零手抄）。
//!
//! 用法：`cargo run -p rr3-codegen`（仓根执行，写生成文件）；`-- --check`（只比对不写，
//! 漂移退出 1——门禁用）。

mod axis;
mod board;
mod boot;
mod budget;
mod chain;
mod cloud;
mod emit;
mod fw;
mod pins;
mod probe;
mod res;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// 仓根（Cargo.toml 的 rock3-tools/cli/rr3-codegen 上两级）。
fn repo_root() -> PathBuf {
    let raw = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    // canonicalize 只为消掉 `..`；失败（异常挂载/权限）就退回原路径，读写会在
    // 具体文件处点名失败，不让路径解析 panic 抢走归因。
    raw.canonicalize().unwrap_or(raw)
}

/// fail-closed 收口：任何一条错误都不写生成文件（宁可不生成，不许带病落盘）。
pub(crate) fn die(errs: &[String]) -> ! {
    for e in errs {
        eprintln!("rr3-codegen: {e}");
    }
    std::process::exit(1);
}

/// 读真值文件（缺件/不可读直接收口——生成器没有"缺件继续"的语义）。
pub(crate) fn rr3_read(root: &Path, rel: &str) -> String {
    let path = root.join(rel);
    let shown = emit::rr3_rel(root, &path);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| die(&[format!("读 {} 失败: {e}", shown.display())]))
}

/// 参数门：只认 `--check`，未知参数点名拒收（拼错 `--chek` 不得静默落盘改写生成物）。
fn rr3_parse_args<T: AsRef<OsStr>>(argv: &[T]) -> Result<bool, String> {
    let mut check_only = false;
    for a in argv {
        if a.as_ref() == OsStr::new("--check") {
            check_only = true;
        } else {
            return Err(format!(
                "未知参数 {}（用法：rr3-codegen [--check]）",
                a.as_ref().to_string_lossy()
            ));
        }
    }
    Ok(check_only)
}

fn main() {
    let argv: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let check_only = rr3_parse_args(&argv).unwrap_or_else(|e| die(&[e]));
    let root = repo_root();
    let mut errs: Vec<String> = Vec::new();

    let (board, audio_gen) = board::rr3_board_gen(&root, &mut errs);
    let (axes, axes_ui) = axis::rr3_axis_gen(&root, &mut errs);
    let probe = probe::rr3_probe_gen(&root, &mut errs);
    let chain = chain::rr3_chain_gen(&root, &mut errs);
    let cloud = cloud::rr3_cloud_gen(&root, &mut errs);
    let (boot_fw, boot_defs) = boot::rr3_boot_gen(&root, &mut errs);
    let (pins_classic, pins_s3) = pins::rr3_pins_gen(&root, &mut errs);
    let (fw_env, fw_classic, fw_s3) = fw::rr3_fw_gen(&root, &mut errs);
    let res = res::rr3_res_gen(&root, &mut errs);
    if !errs.is_empty() {
        die(&errs);
    }

    // 十五份生成物同批对账（N-33 加 fw_plan/双分区表；E3-2 拆 audio_gen/axis_ui_gen）：任一份漂移都退出 1。
    emit::rr3_emit(&root, &root.join(board::OUT), board, check_only);
    emit::rr3_emit(&root, &root.join(board::AUDIO_OUT), audio_gen, check_only);
    emit::rr3_emit(&root, &root.join(axis::OUT), axes, check_only);
    emit::rr3_emit(&root, &root.join(axis::UI_OUT), axes_ui, check_only);
    emit::rr3_emit(&root, &root.join(probe::OUT), probe, check_only);
    emit::rr3_emit(&root, &root.join(chain::OUT), chain, check_only);
    emit::rr3_emit(&root, &root.join(chain::CLOUD_OUT), cloud, check_only);
    emit::rr3_emit(&root, &root.join(boot::FW_OUT), boot_fw, check_only);
    emit::rr3_emit(&root, &root.join(boot::DEFAULTS_OUT), boot_defs, check_only);
    emit::rr3_emit(
        &root,
        &root.join(pins::CLASSIC_OUT),
        pins_classic,
        check_only,
    );
    emit::rr3_emit(&root, &root.join(pins::S3_OUT), pins_s3, check_only);
    emit::rr3_emit(&root, &root.join(fw::ENV_OUT), fw_env, check_only);
    emit::rr3_emit(&root, &root.join(fw::CLASSIC_OUT), fw_classic, check_only);
    emit::rr3_emit(&root, &root.join(fw::S3_OUT), fw_s3, check_only);
    emit::rr3_emit(&root, &root.join(res::OUT), res, check_only);
}

#[cfg(test)]
mod tests {
    use super::rr3_parse_args;

    #[test]
    fn args_fail_closed() {
        assert!(!rr3_parse_args::<&str>(&[]).unwrap());
        assert!(rr3_parse_args(&["--check"]).unwrap());
        let e = rr3_parse_args(&["--chek"]).unwrap_err();
        assert!(e.contains("未知参数") && e.contains("--chek"), "{e}");
    }

    /// chain 契约缺段/错型须逐项进 errs（不得静默生成空常量表）。
    #[test]
    fn chain_shape_errs() {
        let dir = std::env::temp_dir().join(format!("rr3-cg-chain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rel = dir.join("rock3-contracts/capability");
        std::fs::create_dir_all(&rel).unwrap();
        std::fs::write(
            rel.join("chain-contract.toml"),
            "schema_version = 1\ncontract = \"chain-contract\"\n",
        )
        .unwrap();
        let mut errs = Vec::new();
        let _ = super::chain::rr3_chain_gen(&dir, &mut errs);
        assert!(errs.len() >= 6, "缺段须逐项点名: {}", errs.len());
        let joined = errs.join("; ");
        assert!(joined.contains("states"), "{joined}");
        assert!(joined.contains("limits"), "{joined}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N-21①：契约数字矛盾必须生成失败（认知预算/阶段预算/尝试数同源/播报预算）。
    #[test]
    fn chain_budget_fail_closed() {
        let real = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../rock3-contracts/capability/chain-contract.toml"
        );
        let base = std::fs::read_to_string(real).expect("读真契约");
        let cases = [
            (
                "认知预算",
                "turn_deadline_ms = 45000",
                "turn_deadline_ms = 15000",
            ),
            ("阶段预算", "timeout_ms = 18000", "timeout_ms = 8000"),
            (
                "尝试数",
                "name = \"intent\"\nowner = \"brain\"\ntimeout_ms = 12500\nmax_attempts = 2",
                "name = \"intent\"\nowner = \"brain\"\ntimeout_ms = 12500\nmax_attempts = 1",
            ),
            (
                "播报预算",
                "play_budget_ms = 30000",
                "play_budget_ms = 25000",
            ),
        ];
        for (i, (label, from, to)) in cases.iter().enumerate() {
            assert!(base.contains(from), "真契约缺替换锚点: {from}");
            let dir =
                std::env::temp_dir().join(format!("rr3-cg-budget-{}-{i}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let rel = dir.join("rock3-contracts/capability");
            std::fs::create_dir_all(&rel).unwrap();
            std::fs::write(rel.join("chain-contract.toml"), base.replace(from, to)).unwrap();
            let mut errs = Vec::new();
            let _ = super::chain::rr3_chain_gen(&dir, &mut errs);
            assert!(errs.iter().any(|e| e.contains(label)), "{label}: {errs:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
