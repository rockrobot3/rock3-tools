// SPDX-License-Identifier: Apache-2.0
//! 生成物写盘/对账（`--check` 只比对；漂移/缺席/写失败均退出 1）。
//! 打印一律用仓根相对路径（批1014）：CI 日志与本机日志同形，绝对路径
//! 既有碍阅读又随环境漂移；strip 失败退回原路径，不遮真。

use std::fs;
use std::path::Path;

/// 仓根相对显示：前缀不匹配（异常挂载等）退回原路径，不遮真。
pub(crate) fn rr3_rel<'a>(root: &Path, path: &'a Path) -> &'a Path {
    path.strip_prefix(root).unwrap_or(path)
}

/// 生成物形制门：已存在须普通文件且非符号链接（不跟链把生成物写穿目标、不碰 FIFO）。
fn rr3_emit_form(path: &Path, shown: &Path) -> Result<(), String> {
    let Ok(md) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    let ft = md.file_type();
    if ft.is_symlink() {
        return Err(format!(
            "生成目标 {} 是符号链接（拒绝跟随）",
            shown.display()
        ));
    }
    ft.is_file().then_some(()).ok_or_else(|| {
        format!(
            "生成目标 {} 不是普通文件（拒绝读写，防 FIFO/设备阻塞）",
            shown.display()
        )
    })
}

/// 写盘或对账一份生成物。
pub(crate) fn rr3_emit(root: &Path, path: &Path, text: String, check_only: bool) {
    let shown = rr3_rel(root, path);
    if let Err(e) = rr3_emit_form(path, shown) {
        crate::die(&[e]);
    }
    if check_only {
        if let Err(e) = rr3_emit_check(path, shown, &text) {
            crate::die(&[e]);
        }
    } else {
        fs::write(path, text)
            .unwrap_or_else(|e| crate::die(&[format!("写 {} 失败: {e}", shown.display())]));
        println!("rr3-codegen: 已写 {}", shown.display());
    }
}

/// 只比对不写：一致打行；缺席/漂移/读失败点名路径退错（由调用方统一 die）。
fn rr3_emit_check(path: &Path, shown: &Path, text: &str) -> Result<(), String> {
    rr3_emit_form(path, shown)?;
    let existing = fs::read_to_string(path).map_err(|e| {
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
