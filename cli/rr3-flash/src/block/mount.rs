// SPDX-License-Identifier: Apache-2.0
//! 系统盘判定（`block` 子模块）：挂载源直比，以及 `/dev/root` 这类内核虚拟源
//! 经 `/proc/self/mountinfo` 主次设备号 + `/sys/dev/block` 反查真实盘名。
//! 无法反查时按系统盘处理（fail-closed），避免根盘经 `--allow-fixed` 被误写。

use std::path::Path;

use super::{rr3_base_name, rr3_read_cap, Rr3SysView};

fn rr3_sys_mnt(mnt: &str) -> bool {
    matches!(mnt, "/" | "/boot" | "/boot/firmware")
}

fn rr3_mnt_hit(src: &str, base: &str) -> bool {
    src.starts_with("/dev/") && rr3_base_name(Path::new(src)) == base
}

fn rr3_mm_find<'a>(text: &'a str, mnt: &str) -> Option<&'a str> {
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let _ = it.next();
        let _ = it.next();
        let Some(mm) = it.next() else {
            continue;
        };
        let _ = it.next();
        if it.next() == Some(mnt) {
            return Some(mm);
        }
    }
    None
}

fn rr3_link_base(view: &Rr3SysView<'_>, mm: &str) -> Option<String> {
    let target = std::fs::read_link(view.dev_block.join(mm)).ok()?;
    let name = target.file_name()?.to_str()?;
    Some(rr3_base_name(Path::new(name)))
}

fn rr3_dev_base(view: &Rr3SysView<'_>, mnt: &str) -> Option<String> {
    let text = rr3_read_cap(view.mountinfo, 1_048_576).ok()?;
    let mm = rr3_mm_find(&text, mnt)?;
    rr3_link_base(view, mm)
}

fn rr3_root_hit(view: &Rr3SysView<'_>, mnt: &str, base: &str) -> bool {
    rr3_dev_base(view, mnt).is_none_or(|b| b == base)
}

pub(crate) fn rr3_is_system(dev: &Path, view: &Rr3SysView<'_>) -> bool {
    let Ok(text) = rr3_read_cap(view.mounts, 1_048_576) else {
        return true;
    };
    let base = rr3_base_name(dev);
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let src = it.next().unwrap_or("");
        let mnt = it.next().unwrap_or("");
        if !rr3_sys_mnt(mnt) {
            continue;
        }
        if rr3_mnt_hit(src, &base) {
            return true;
        }
        if src == "/dev/root" && rr3_root_hit(view, mnt, &base) {
            return true;
        }
    }
    false
}
