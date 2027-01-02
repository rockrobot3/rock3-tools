// SPDX-License-Identifier: Apache-2.0
//! 逐模块装配面：manifest 事实解析、装机改写、config/可执行件/opt 落位。
//!
//! 判据要点：module.toml 的 name 必须与目录名一致（facts 交叉核验）；entry
//! 装机绝对化后重解析复核；缺 bin/config 按警告+整模块跳过（不带病装）。
//!
//! 拆分动因：`pack/stage.rs` 513 行，模块装配与骨架/真值落树分属两簇。

use super::*;

/// 单模块落 staging：注入 bin 按 entry 落位（entry 装机绝对由 manifest 改写给），
/// config 与可选原子件/编排/形态档按"在位即纯副本"随装。
pub(super) fn rr3_stage_module(cfg: &Rr3PackConfig, root: &Path, name: &str) -> Result<(), String> {
    let mod_src = cfg.payload.join("rr3-modules").join(name);
    let staged = root.join("modules").join(name);
    let (_facts, entry_path) = rr3_stage_manifest(&mod_src, &staged, name)?;
    rr3_stage_bin(&mod_src, &entry_path, name)?;
    rr3_stage_cfg(cfg, &staged, name)?;
    rr3_stage_opt(cfg, &staged, name)
}

/// manifest 改写落位 + entry 父目录就绪；返回 facts 与 entry 装机路径。
fn rr3_stage_manifest(
    mod_src: &Path,
    staged: &Path,
    name: &str,
) -> Result<(rrd::manifest::Rr3ManifestFacts, PathBuf), String> {
    let (text, facts) = rr3_mod_facts(mod_src, name)?;
    rr3_stage_mod_write(staged, name, &text, &facts)?;
    let entry_path = staged.join(&facts.entry);
    rr3_stage_entry_dir(&entry_path)?;
    Ok((facts, entry_path))
}

/// manifest 改写落位（entry 父目录由调用方按装机路径再就绪）。
fn rr3_stage_mod_write(
    staged: &Path,
    name: &str,
    text: &str,
    facts: &rrd::manifest::Rr3ManifestFacts,
) -> Result<(), String> {
    fs::create_dir_all(staged).map_err(|e| format!("建目录 {} 失败: {e}", staged.display()))?;
    rr3_stage_toml_write(staged, name, text, facts)
}

/// manifest 改写（entry 装机绝对化）后落位。
fn rr3_stage_toml_write(
    staged: &Path,
    name: &str,
    text: &str,
    facts: &rrd::manifest::Rr3ManifestFacts,
) -> Result<(), String> {
    let installed_entry = format!("{RR3_INSTALL_ROOT}/modules/{name}/{}", facts.entry);
    let rewritten = rr3_manifest_rewrite(text, &installed_entry, &facts.entry, name)?;
    fs::write(staged.join("module.toml"), rewritten)
        .map_err(|e| format!("写 {}/module.toml 失败: {e}", staged.display()))
}

/// entry 父目录就绪（入口可能带子目录）。
fn rr3_stage_entry_dir(entry_path: &Path) -> Result<(), String> {
    if let Some(parent) = entry_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("建目录 {} 失败: {e}", parent.display()))?;
    }
    Ok(())
}

/// 读取并校验注入产物 manifest：文件在否 → 解析 → 目录名与 manifest.name 一致
/// → entry 安全（绝对路径/上级目录逃逸在此拒）。
fn rr3_mod_facts(
    mod_src: &Path,
    name: &str,
) -> Result<(String, rrd::manifest::Rr3ManifestFacts), String> {
    let manifest_src = mod_src.join("manifest.toml");
    let (text, facts) = rr3_facts_load(&manifest_src, name)?;
    rr3_name_agree(&facts, name)?;
    rr3_entry_ok(&facts.entry, name)?;
    rr3_entry_free(&facts.entry, name)?;
    Ok((text, facts))
}

/// 随装保留名（打包器落位的 module.toml/config 档/原子树根）：entry 与之同名会在
/// 落树时互相覆盖（manifest 被 bin 覆盖或 bin 被 config 覆盖），产出带病包。
const RR3_RESERVED_ENTRY: [&str; 6] = [
    "module.toml",
    "config.toml",
    "config-esp32.toml",
    "config-pi4b.toml",
    "composite.toml",
    "atoms",
];

/// entry 首段不得占用随装保留名（点名称模块与 entry）。
fn rr3_entry_free(entry: &str, name: &str) -> Result<(), String> {
    let first = entry.split('/').next().unwrap_or(entry);
    if RR3_RESERVED_ENTRY.contains(&first) {
        return Err(format!(
            "模块 {name} 的 entry {entry} 与随装保留件同名（{first} 由打包器落位，会互相覆盖，打包拒绝）"
        ));
    }
    Ok(())
}

/// 注入产物 manifest 读入并解析（在场门与两条错误文案逐字保留）。
fn rr3_facts_load(
    manifest_src: &Path,
    name: &str,
) -> Result<(String, rrd::manifest::Rr3ManifestFacts), String> {
    let text = rr3_facts_text(manifest_src, name)?;
    let facts = rr3_facts_parse(&text, name)?;
    Ok((text, facts))
}

/// manifest 文本读入（缺席先点名，读失败带路径）。
fn rr3_facts_text(manifest_src: &Path, name: &str) -> Result<String, String> {
    if !rr3_plain_file(manifest_src) {
        return Err(format!(
            "模块 {name} 注入产物不完整: {} 缺席（约定 rr3-modules/<name>/manifest.toml）",
            manifest_src.display()
        ));
    }
    // 批831：manifest 读取走 rrd 的带帽入口。
    rrd::read::rr3_text_read(manifest_src, rrd::read::RR3_TEXT_FILE_MAX)
        .map_err(|e| format!("读 {} 失败: {e}", manifest_src.display()))
}

/// manifest 文本解析（坏形点名注入产物来源）。
fn rr3_facts_parse(text: &str, name: &str) -> Result<rrd::manifest::Rr3ManifestFacts, String> {
    rr3_manifest_parse(text).map_err(|errs| {
        format!(
            "模块 {name} 的 manifest 解析失败: {}（注入产物须是仓内 module.toml 的副本）",
            errs.join("; ")
        )
    })
}

/// 目录名与 manifest.name 必须一致（注入产物自相矛盾即拒）。
fn rr3_name_agree(facts: &rrd::manifest::Rr3ManifestFacts, name: &str) -> Result<(), String> {
    if facts.name != name {
        return Err(format!(
            "模块目录名 {name} 与 manifest.name {} 不一致（注入产物自相矛盾，打包拒绝）",
            facts.name
        ));
    }
    Ok(())
}

/// 仓内 config.toml 随包：模块开机即读 manifest 同目录 config.toml，缺件必重启环。
fn rr3_stage_cfg(cfg: &Rr3PackConfig, staged: &Path, name: &str) -> Result<(), String> {
    let config_src = cfg
        .repo
        .join("rock3-modules")
        .join(name)
        .join("config.toml");
    if !rr3_plain_file(&config_src) {
        return Err(format!(
            "仓内文件缺席: {}（模块开机即读 manifest 同目录 config.toml，缺件必重启环——随包必带）",
            config_src.display()
        ));
    }
    rr3_copy_file(
        &config_src,
        &staged.join("config.toml"),
        &format!("复制 {name} config.toml 失败"),
    )?;
    Ok(())
}

/// 注入 bin 按 entry 落位。
fn rr3_stage_bin(mod_src: &Path, entry_path: &Path, name: &str) -> Result<(), String> {
    let bin_src = mod_src.join("bin");
    if !rr3_plain_file(&bin_src) {
        return Err(format!(
            "模块 {name} 注入产物不完整: {} 缺席（rust 模块约定 rr3-modules/<name>/{{bin,manifest.toml}}）",
            bin_src.display()
        ));
    }
    rr3_copy_file(&bin_src, entry_path, &format!("复制 {name} bin 失败"))?;
    Ok(())
}

/// 可选随装件（G4/C1：组合件编排与原子件声明树；形态档 config-esp32 同款纪律，
/// 在位即纯副本——缺省不是错误，模块形态允许无原子件/无编排）。
fn rr3_stage_opt(cfg: &Rr3PackConfig, staged: &Path, name: &str) -> Result<(), String> {
    let repo_mod = cfg.repo.join("rock3-modules").join(name);
    rr3_stage_opt_files(&repo_mod, staged, name)?;
    rr3_stage_opt_tree(
        &repo_mod.join("atoms"),
        &staged.join("atoms"),
        &format!("复制 {name} atoms 树失败"),
    )
}

/// 模块可选随装单文件清单（形态档与编排声明）。
const RR3_OPT_FILES: [&str; 3] = ["config-esp32.toml", "config-pi4b.toml", "composite.toml"];

/// 三件可选单文件（config-esp32 / config-pi4b / composite）随装，缺席合法跳过。
fn rr3_stage_opt_files(repo_mod: &Path, staged: &Path, name: &str) -> Result<(), String> {
    RR3_OPT_FILES.into_iter().try_for_each(|f| {
        rr3_stage_opt_file(
            &repo_mod.join(f),
            &staged.join(f),
            &format!("复制 {name} {f} 失败"),
        )
    })
}

/// 单件可选随装：来源缺席合法跳过，在位走单 fd 复制原语（链接/特殊文件点名拒）。
fn rr3_stage_opt_file(src: &Path, dst: &Path, ctx: &str) -> Result<(), String> {
    match fs::symlink_metadata(src) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{ctx}: {e}")),
        Ok(_) => rr3_copy_file(src, dst, ctx),
    }
}

/// 单目录可选随装：来源在位即整树复制，缺席合法跳过。
fn rr3_stage_opt_tree(src: &Path, dst: &Path, ctx: &str) -> Result<(), String> {
    if !rr3_real_dir(src) {
        return Ok(());
    }
    rr3_copy_dir(src, dst).map_err(|e| format!("{ctx}: {e}"))
}
