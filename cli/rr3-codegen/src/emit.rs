// SPDX-License-Identifier: Apache-2.0
//! 生成物写盘/对账（`--check` 只比对；漂移/缺席/写失败均退出 1）。
//! 打印一律用仓根相对路径（批1014）：CI 日志与本机日志同形，绝对路径
//! 既有碍阅读又随环境漂移；strip 失败退回原路径，不遮真。

use std::fs;
use std::io::Write;
use std::path::Path;

/// 仓根相对显示：前缀不匹配（异常挂载等）退回原路径，不遮真。
pub(crate) fn rr3_rel<'a>(root: &Path, path: &'a Path) -> &'a Path {
    path.strip_prefix(root).unwrap_or(path)
}

/// 生成物读面（单 fd 形制门）：unix 侧 `O_NOFOLLOW|O_NONBLOCK` 单次 open（符号
/// 链接 open 即 ELOOP、FIFO 不阻塞），随后同句柄 `fstat` 判普通文件——形制
/// 校验与读取共用一个 fd，无「先 symlink_metadata 再按路径读」的 TOCTOU 窗
/// （条目1119 同族）。
fn rr3_open_gen(path: &Path, shown: &Path) -> Result<fs::File, String> {
    let mut opt = fs::OpenOptions::new();
    opt.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = opt.open(path).map_err(|e| {
        format!(
            "生成文件缺席或不可读（{}，先跑一次不带 --check 的生成器落盘）: {e}（不是普通文件或为符号链接均拒，防读穿/FIFO/设备阻塞）",
            shown.display()
        )
    })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!(
            "生成目标 {} 不是普通文件（拒绝读写，防 FIFO/设备阻塞）",
            shown.display()
        ));
    }
    Ok(f)
}

/// 生成物写面（单 fd 形制门）：同 [`rr3_open_gen`] 的 open 旗标＋同句柄 `fstat`
/// 判普通文件后写全量——写与形制校验共用一个 fd，不跟链写穿目标。
fn rr3_emit_write(path: &Path, shown: &Path, body: &[u8]) -> Result<(), String> {
    let mut opt = fs::OpenOptions::new();
    opt.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opt.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut f = opt.open(path).map_err(|e| {
        format!(
            "写 {} 失败: {e}（不是普通文件或为符号链接均拒，防写穿/FIFO 阻塞）",
            shown.display()
        )
    })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!(
            "生成目标 {} 不是普通文件（拒绝读写，防 FIFO/设备阻塞）",
            shown.display()
        ));
    }
    f.write_all(body)
        .map_err(|e| format!("写 {} 失败: {e}", shown.display()))
}

/// 写盘或对账一份生成物。
pub(crate) fn rr3_emit(root: &Path, path: &Path, text: String, check_only: bool) {
    let shown = rr3_rel(root, path);
    if check_only {
        if let Err(e) = rr3_emit_check(path, shown, &text) {
            crate::die(&[e]);
        }
        return;
    }
    if let Err(e) = rr3_emit_write(path, shown, text.as_bytes()) {
        crate::die(&[e]);
    }
    println!("rr3-codegen: 已写 {}", shown.display());
}

/// 只比对不写：一致打行；缺席/漂移/读失败点名路径退错（由调用方统一 die）。
fn rr3_emit_check(path: &Path, shown: &Path, text: &str) -> Result<(), String> {
    use std::io::Read;
    let mut existing = String::new();
    rr3_open_gen(path, shown)?
        .read_to_string(&mut existing)
        .map_err(|e| {
            format!(
                "生成文件缺席或不可读（{}，先跑一次不带 --check 的生成器落盘）: {e}",
                shown.display()
            )
        })?;
    if existing == text {
        println!(
            "rr3-codegen: --check 一致（{} 与真值点同步）",
            shown.display()
        );
        return Ok(());
    }
    Err(format!(
        "生成物与真值点漂移——{} 与重跑结果不一致；\
         在仓根跑 `cargo run -p rr3-codegen` 重生成并审阅（门 f 拟 ⑨-d）",
        shown.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::rr3_emit_check;
    use std::path::Path;

    /// 生成目标为符号链接/FIFO：拒绝跟随与阻塞（不写穿链接目标、不卡 FIFO）。
    #[cfg(unix)]
    #[test]
    fn emit_form_rej() {
        let dir = std::env::temp_dir().join(format!("rr3-emit-form-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.rs");
        std::fs::write(&victim, "untouched").unwrap();
        let link = dir.join("gen.rs");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        let shown = Path::new("gen/gen.rs");
        let e = rr3_emit_check(&link, shown, "x").unwrap_err();
        assert!(e.contains("符号链接"), "{e}");
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
        let fifo = dir.join("fifo.rs");
        let ok = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            let e = rr3_emit_check(&fifo, shown, "x").unwrap_err();
            assert!(e.contains("不是普通文件"), "{e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `--check` 缺席/漂移错误必须点名仓根相对路径，不只剩裸 io 错误。
    #[test]
    fn emit_check_names_path() {
        let p = std::env::temp_dir().join(format!("rr3-emit-check-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let shown = Path::new("gen/x.rs");
        let e = rr3_emit_check(&p, shown, "x").unwrap_err();
        assert!(e.contains("gen/x.rs"), "缺席须点名路径: {e}");
        std::fs::write(&p, "x").unwrap();
        assert!(rr3_emit_check(&p, shown, "x").is_ok());
        let e = rr3_emit_check(&p, shown, "y").unwrap_err();
        assert!(e.contains("漂移") && e.contains("gen/x.rs"), "{e}");
        let _ = std::fs::remove_file(&p);
    }
}
