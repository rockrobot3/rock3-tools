// SPDX-License-Identifier: Apache-2.0
//! 落盘原语：目录树拷贝、清单改写与模块名枚举。

use super::*;

/// 递归拷贝目录树（模块 atoms 子树等可选件落位用）。只处理普通文件与目录；符号
/// 链接/特殊文件一律点名拒绝——注入产物是仓内包的纯副本，出现链接是装配契约事故，
/// 不静默跟随。
pub(super) fn rr3_copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("建目录 {} 失败: {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("读目录 {} 失败: {e}", src.display()))?;
    rr3_copy_entries(entries, src, dst)
}

/// 逐条目复制（目录读错的文案带来源路径）。
fn rr3_copy_entries(mut entries: fs::ReadDir, src: &Path, dst: &Path) -> Result<(), String> {
    entries.try_for_each(|e| {
        let e = e.map_err(|err| format!("读目录 {} 失败: {err}", src.display()))?;
        rr3_copy_entry(&e, dst)
    })
}

/// 单个条目：目录递归、普通文件复制，其余（链接/特殊文件）点名拒绝。
fn rr3_copy_entry(e: &fs::DirEntry, dst: &Path) -> Result<(), String> {
    let from = e.path();
    let to = dst.join(e.file_name());
    let ft = e
        .file_type()
        .map_err(|err| format!("取 {} 类型失败: {err}", from.display()))?;
    if ft.is_dir() {
        return rr3_copy_dir(&from, &to);
    }
    rr3_copy_node(ft, from, to)
}

/// 非目录条目：普通文件复制，链接/特殊文件点名拒绝。
fn rr3_copy_node(ft: fs::FileType, from: PathBuf, to: PathBuf) -> Result<(), String> {
    if ft.is_file() {
        return rr3_copy_plain(&from, &to);
    }
    Err(format!(
        "目录树含非普通文件（{}）——拷贝面只接受普通文件与目录，打包拒绝",
        from.display()
    ))
}

/// 普通文件复制（错误带来源路径）。
fn rr3_copy_plain(from: &Path, to: &Path) -> Result<(), String> {
    rr3_copy_file(from, to, &format!("复制 {} 失败", from.display()))
}

/// 打包面单文件复制原语（根因单点）：源按 rr-ipc 单 fd 形制门打开（unix
/// `O_NOFOLLOW|O_NONBLOCK` 单次 open＋同句柄 `fstat` 判普通文件——形制校验与
/// 拷贝共用一个 fd，无「先 symlink_metadata 再按路径 fs::copy」的 TOCTOU 窗，
/// 条目1120 同族），全量拷入目标并按源句柄权限位落权（保留模块可执行位）。
/// `ctx` 为调用方错误前缀（点名产物/相对路径）。
pub(super) fn rr3_copy_file(from: &Path, to: &Path, ctx: &str) -> Result<(), String> {
    let mut src = rr_ipc::read::rr3_open_regular(from).map_err(|e| format!("{ctx}: {e}"))?;
    let md = src.metadata().map_err(|e| format!("{ctx}: {e}"))?;
    let mut dst = fs::File::create(to).map_err(|e| format!("{ctx}: {e}"))?;
    std::io::copy(&mut src, &mut dst).map_err(|e| format!("{ctx}: {e}"))?;
    dst.set_permissions(md.permissions())
        .map_err(|e| format!("{ctx}: {e}"))?;
    Ok(())
}

/// 打包面的 entry 改写（B45 起委托 rrd 单点 [`rrd::manifest::rr3_manifest_rewrite`]）：
/// 打包与演练布局共用同一实现，四道门与文案不再各写一份。
pub(super) fn rr3_manifest_rewrite(
    text: &str,
    installed_entry: &str,
    facts_entry: &str,
    module: &str,
) -> Result<String, String> {
    rrd::manifest::rr3_manifest_rewrite(text, installed_entry, facts_entry, module)
}

/// 列出注入产物里的模块名（升序——staging 落位与出错点名都要确定性，read_dir 序不可靠）。
pub(super) fn rr3_module_names(payload: &Path) -> Result<Vec<String>, String> {
    let dir = payload.join("rr3-modules");
    let mut names = rr3_names_read(&dir)?;
    names.sort();
    rr3_names_nonempty(&names, &dir)?;
    Ok(names)
}

/// 注入目录下的子目录名（read_dir 序不可靠，排序归调用方）。
fn rr3_names_read(dir: &Path) -> Result<Vec<String>, String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("读注入目录 {} 失败: {e}", dir.display()))?;
    rr3_names_of(entries, dir)
}

/// 遍历注入目录条目，取出子目录名（排序归调用方）；非目录条目点名拒收，
/// 不静默丢（注入目录只允许 rr3-modules/<name>/ 目录）。
fn rr3_names_of(entries: fs::ReadDir, dir: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for e in entries {
        let e = e.map_err(|err| format!("读注入目录 {} 失败: {err}", dir.display()))?;
        names.push(rr3_dir_name(&e, dir)?);
    }
    Ok(names)
}

/// 单条目的目录名（非目录或非 UTF-8 名称点名拒；file_type 不跟随符号链接）。
fn rr3_dir_name(e: &fs::DirEntry, dir: &Path) -> Result<String, String> {
    let ft = e
        .file_type()
        .map_err(|err| format!("取 {} 类型失败: {err}", e.path().display()))?;
    if !ft.is_dir() {
        return Err(format!(
            "注入目录 {} 含非目录条目 {}（约定只放 rr3-modules/<name>/ 目录）",
            dir.display(),
            e.path().display()
        ));
    }
    e.file_name().to_str().map(str::to_string).ok_or_else(|| {
        format!(
            "注入目录 {} 含非 UTF-8 模块名: {}",
            dir.display(),
            e.path().display()
        )
    })
}

/// 打包源文件判据：普通文件且自身不是符号链接（`symlink_metadata` 不跟随——
/// 注入产物/仓内随装件出现链接是装配契约事故，不静默复制链接目标内容）。
pub(super) fn rr3_plain_file(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

/// 打包源目录判据：真实目录且自身不是符号链接（同上，不跟随）。
pub(super) fn rr3_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// 模块名单非空门（空注入目录不得出包）。
fn rr3_names_nonempty(names: &[String], dir: &Path) -> Result<(), String> {
    if names.is_empty() {
        return Err(format!(
            "注入目录 {} 无模块（约定 rr3-modules/<name>/{{bin,manifest.toml}}，至少一个模块）",
            dir.display()
        ));
    }
    Ok(())
}
