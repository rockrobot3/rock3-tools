// SPDX-License-Identifier: Apache-2.0
//! 块设备路径解析：by-id/by-label 符号链接解析为真实设备路径后再做 sysfs 探测。

use std::path::{Path, PathBuf};

pub(super) fn rr3_dev_path(dev: &Path) -> PathBuf {
    let link = std::fs::symlink_metadata(dev).is_ok_and(|m| m.file_type().is_symlink());
    if link {
        std::fs::canonicalize(dev).unwrap_or_else(|_| dev.to_path_buf())
    } else {
        dev.to_path_buf()
    }
}
