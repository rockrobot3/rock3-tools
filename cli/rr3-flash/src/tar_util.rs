// SPDX-License-Identifier: Apache-2.0
//! 外部 tar 调用单点（0.0.8 R3-a2）：host 快照与部署包供给共用同一错误归因，
//! 避免两处复制 tar 启动/退出码/错误文案逻辑。

use std::ffi::OsString;
use std::process::Command;

use crate::err::{rr3_err, Rr3Err, RR3_FLASH};

pub(crate) fn rr3_tar_run(args: &[OsString], what: &str, hint: &str) -> Result<Vec<u8>, Rr3Err> {
    let out = Command::new("tar").args(args).output().map_err(|e| {
        rr3_err(
            RR3_FLASH,
            format!("tar 不可用（{what}）: {e}"),
            "安装 tar/gzip 后重试",
        )
    })?;
    if !out.status.success() {
        return Err(rr3_err(
            RR3_FLASH,
            format!(
                "tar {what} 失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            hint,
        ));
    }
    Ok(out.stdout)
}
