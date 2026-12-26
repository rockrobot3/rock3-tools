// SPDX-License-Identifier: Apache-2.0
//! rr3-pack —— 发行版快路 deb 打包器（ADR-0013 裁定 5）：两份真值 → 一个 deb。
//!
//! 输入：`--payload` 注入产物（rrd / rr3-ctl / rr3-ota-ctl / 模块 bin 或包树 + manifest）；
//! `--repo` 仓根（装配单、contracts 六册、`rock3-hardware/machines/` 与轴档案、模块 config）。
//! 成员清单真值只有 rrd `rr3_truth_set` 一份——打包面照单收口；打包前按装载同判据预验，
//! 坏单不出包。
//!
//! 布局：`/usr/bin/{rrd,rr3-ctl,rr3-ota-ctl}` + `/usr/lib/rockrobot3/{profiles,contracts,
//! modules,hardware}` + `rrd.service` + `DEBIAN/{control,postinst}`（staging 纯 Rust 可单测）。
//! 内容改写只有两处（其余字节零差异）：entry 装机改写——manifest.entry 换成装机绝对路径
//! （线上注册门禁要求绝对路径），只改引号内一个值；`rrd.service` 的 `--profile` 装机位随
//! `--profile` 同步改写（模板锚定 distro）——锚点缺席即 fail-closed。

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use rrd::manifest::rr3_manifest_parse;

/// deb 包名/版本/装机根。版本唯一真源 = 仓根 `VERSION`（编译期嵌入，树内不落
/// 第二份字面量；2026-11-23 部署链实录：缺省值曾长期落后板上版本，裸跑产出的包
/// 被判降级并静默回退）。发版用 [`RR3_DEB_VERSION_ENV`] 覆盖，包名与控制字段同源。
const RR3_DEB_PACKAGE: &str = "rockrobot3";
const RR3_PRODUCT_VERSION: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../VERSION"));
const RR3_INSTALL_ROOT: &str = "/usr/lib/rockrobot3";
/// 版本覆盖环境变量：发版流水线与部署脚本同读一处，避免"包名 0.0.6 / control
/// 0.0.5"这类两处真值漂移。
const RR3_DEB_VERSION_ENV: &str = "RR3_DEB_VERSION";

/// 发版元数据 env 读口（单一裁决）：未设/空白 → `def`；非 UTF-8 → 点名 `Err`
/// （不静默回落缺省：发版流水线注入坏值会静默产出落后版本/占位维护者身份，
/// 正是 2026-11-23 版本漂移事故的形状）。
pub(crate) fn rr3_meta_env(
    name: &str,
    raw: Option<std::ffi::OsString>,
    def: &str,
) -> Result<String, String> {
    let s = match raw {
        Some(os) => os.into_string().map_err(|_| {
            format!("环境变量 {name} 已设置但非 UTF-8（拒绝回落缺省，fail-closed）")
        })?,
        None => String::new(),
    };
    let v = s.trim();
    if v.is_empty() {
        Ok(def.to_string())
    } else {
        Ok(v.to_string())
    }
}

/// 本次出包版本（环境变量优先，缺省值为本地/演练档）。
pub(crate) fn rr3_deb_version() -> Result<String, String> {
    rr3_meta_env(
        RR3_DEB_VERSION_ENV,
        std::env::var_os(RR3_DEB_VERSION_ENV),
        RR3_PRODUCT_VERSION.trim(),
    )
}

#[cfg(test)]
mod meta_env_tests {
    use super::rr3_meta_env;

    /// 发版元数据 env 裁决（S49-216）：未设/空白回落缺省；非 UTF-8 点名 Err，不静默回落。
    #[test]
    fn meta_env_bad_named() {
        assert_eq!(
            rr3_meta_env("RR3_DEB_VERSION", None, "0.0.8"),
            Ok("0.0.8".into())
        );
        assert_eq!(
            rr3_meta_env("RR3_DEB_VERSION", Some(" 0.0.9 ".into()), "0.0.8"),
            Ok("0.0.9".into())
        );
        assert_eq!(
            rr3_meta_env("RR3_DEB_VERSION", Some("  ".into()), "0.0.8"),
            Ok("0.0.8".into())
        );
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;
            let bad = OsString::from_vec(vec![0xff]);
            let e = rr3_meta_env("RR3_DEB_VERSION", Some(bad), "0.0.8").unwrap_err();
            assert!(
                e.contains("RR3_DEB_VERSION") && e.contains("非 UTF-8"),
                "{e}"
            );
        }
    }
}

/// systemd 单元实体在 rock3-base/os/distro/units/rrd.service，include_str! 编译期嵌入：
/// 文件缺席直接编译失败（比运行期读 --repo 再报错更早），打包器对 repo 布局的依赖
/// 只剩 --repo 下的 rock3-profiles/contracts/hardware 三个数据目录与各模块 config.toml。
/// 路径以 CARGO_MANIFEST_DIR 构建期注入（基-32：不手写跨仓层数）。
const RR3_SERVICE_UNIT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../rock3-base/os/distro/units/rrd.service"
));

/// 打包配置
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rr3PackConfig {
    payload: PathBuf,
    repo: PathBuf,
    out: PathBuf,
    /// deb Architecture 字段。缺省 arm64（出厂目标 aarch64）；CI 容器冒烟按
    /// `dpkg --print-architecture` 传 amd64——架构跟着真产物走，不硬编码。
    arch: String,
    /// 装机装配单仓根相对路径（如 `rock3-profiles/variants/distro.toml`）。缺省
    /// distro 装配单不破坏既有调用方（CI distro-smoke、pack-arm64.sh）；换机型 =
    /// `--profile <path>`，staging 装机位去掉顶层 `rock3-` 前缀后落位（仓内
    /// `rock3-profiles/...` → 装机 `profiles/...`）——出包链不再只认
    /// distro 一份（H4/C2，0.0.5 批K）。
    /// rrd.service ExecStart 的装机位随路径同步改写（缺省 distro 恒等，见模块头注②）。
    profile: String,
    stage_only: bool,
    /// 直接落到一棵已存在的目标根（Buildroot TARGET_DIR）：只装 usr/bin 三件 +
    /// 模块树 + 装载真值集，不写 DEBIAN/systemd、不调 dpkg-deb。保底轨
    /// post-build.sh 与快路轨共用同一套 entry 改写/真值集裁定。
    install_root: Option<PathBuf>,
}

// 入口是 crate root：子模块按 src/ 解析，故显式给路径（模块体在 pack/ 下）。
#[path = "pack/args.rs"]
mod args;
#[path = "pack/copy.rs"]
mod copy;
#[path = "pack/deb.rs"]
mod deb;
#[path = "pack/stage.rs"]
mod stage;
#[cfg(test)]
mod tests;

use args::*;
use copy::*;
use deb::*;
use stage::*;

fn rr3_pack(cfg: &Rr3PackConfig) -> Result<String, String> {
    let stage = rr3_stage(cfg)?;
    rr3_pack_from(cfg, &stage)
}

/// staging 树就绪后的两条出口（`--stage-only` 直接收兵，否则出 deb）。
fn rr3_pack_from(cfg: &Rr3PackConfig, stage: &Path) -> Result<String, String> {
    if cfg.stage_only {
        return Ok(format!(
            "staging 树就绪（--stage-only，未调 dpkg-deb）: {}",
            stage.display()
        ));
    }
    rr3_pack_deb(cfg, stage)
}

/// 出 deb 并给出产物与 staging 树路径。
fn rr3_pack_deb(cfg: &Rr3PackConfig, stage: &Path) -> Result<String, String> {
    rr3_build_deb(stage, &cfg.out)?;
    Ok(format!(
        "deb 就绪: {}（staging 树: {}）",
        cfg.out.display(),
        stage.display()
    ))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a.as_str() == "--print-slots") {
        match rr3_print_slots(&args) {
            Ok(text) => {
                print!("{text}");
                return;
            }
            Err(e) => {
                eprintln!("rr3-pack: {e}");
                std::process::exit(1);
            }
        }
    }
    let cfg = rr3_pack_cfg(&args);
    let res = if cfg.install_root.is_some() {
        rr3_install_tree(&cfg).map(|root| format!("目标根装配就绪: {}", root.display()))
    } else {
        rr3_pack(&cfg)
    };
    match res {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("rr3-pack: {e}");
            std::process::exit(1);
        }
    }
}

/// 启用槽位读口（批356）：按装配单打印 `[enabled_slots]` 的模块名，升序一行一个。
///
/// 模块名单真值只有装配单一处（rrd 的解析器）：Buildroot 注入循环与镜像断言都吃
/// 这份清单，CI 不再手抄六件——加模块只改装配单，两处自动跟随。`rr3-brain` 也在
/// 清单里，构建侧按工具链分档（musl / glibc）由调用方分流，读口不掺构建策略。
fn rr3_print_slots(args: &[String]) -> Result<String, String> {
    let Some(repo) = rr3_slot_arg(args, "--repo") else {
        return Err("--print-slots 需要 --repo <仓根>".to_string());
    };
    let profile = rr3_profile_arg(args)?;
    rr3_profile_ok(&profile)?;
    let path = Path::new(&repo).join(&profile);
    // 批831：装配单读取走 rrd 的带帽入口（打包器不另写第二份读逻辑）。
    let text = rrd::read::rr3_text_read(&path, rrd::read::RR3_TEXT_FILE_MAX)
        .map_err(|e| format!("读装配单 {} 失败: {e}", path.display()))?;
    let parsed = rrd::profile::rr3_profile_parse(&text)
        .map_err(|errs| format!("装配单 {} 解析失败: {}", path.display(), errs.join("; ")))?;
    if parsed.enabled_slots.is_empty() {
        return Err(format!(
            "装配单 {} 的 [enabled_slots] 为空（镜像无从装配）",
            path.display()
        ));
    }
    let mut out = String::new();
    for name in parsed.enabled_slots.keys() {
        out.push_str(name);
        out.push('\n');
    }
    Ok(out)
}

/// `--profile` 取数：缺席回落缺省 distro 装配单；在场但缺值/吞下一开关即点名拒，
/// 不静默回落到 distro（否则拼漏的 `--profile` 会读出另一份装配单的槽位清单）。
fn rr3_profile_arg(args: &[String]) -> Result<String, String> {
    let Some(i) = args.iter().position(|a| a.as_str() == "--profile") else {
        return Ok("rock3-profiles/variants/distro.toml".to_string());
    };
    let Some(v) = args
        .get(i + 1)
        .filter(|v| !v.is_empty() & !v.starts_with("--"))
    else {
        return Err("--profile 缺参数值（须给 rock3-profiles/... 路径）".to_string());
    };
    Ok(v.clone())
}

/// 单值选项取数（`--flag value`），缺席/空值/疑似下一开关回 None。
fn rr3_slot_arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a.as_str() == flag)
        .and_then(|i| args.get(i + 1))
        .filter(|v| !v.is_empty())
        .filter(|v| !v.starts_with("--"))
        .cloned()
}

/// 参数解析失败即退 2（用法错误）。
fn rr3_pack_cfg(args: &[String]) -> Rr3PackConfig {
    match rr3_pack_parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rr3-pack: {e}");
            std::process::exit(2);
        }
    }
}
