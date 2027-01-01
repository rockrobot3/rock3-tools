// SPDX-License-Identifier: Apache-2.0
//! 测试临时目录 RAII 守卫（测试结束即清理，避免历史残留占满小容量 tmpfs）。

use std::ops::Deref;
use std::path::{Path, PathBuf};

pub(crate) struct Rr3Tmp(PathBuf);

impl Rr3Tmp {
    pub(crate) fn rr3_new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("rr3-flash-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Deref for Rr3Tmp {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Rr3Tmp {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Rr3Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
