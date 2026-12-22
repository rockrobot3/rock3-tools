// SPDX-License-Identifier: Apache-2.0
//! 块设备子命令（S42-4）：探测/安全门/确认写入，复用 `block` 安全库。

use std::path::Path;

use serde_json::{json, Value};

use crate::args::Rr3Args;
use crate::block::{rr3_block_check, rr3_block_probe, rr3_block_write, Rr3BlockInfo, Rr3SysView};
use crate::err::{rr3_err, Rr3Err, RR3_FLASH, RR3_USAGE};

fn rr3_block_json(info: &Rr3BlockInfo, extra: Value) -> String {
    let mut v = json!({
        "ok": true,
        "command": "block",
        "device": info.path,
        "name": info.name,
        "size": info.size,
        "logical": info.logical,
        "removable": info.removable,
        "system_disk": info.system,
    });
    if let (Some(obj), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        for (k, val) in e {
            obj.insert(k.clone(), val.clone());
        }
    }
    v.to_string()
}

fn rr3_block_text(info: &Rr3BlockInfo) -> String {
    format!(
        "块设备: {} path={} size={}B logical={}B removable={} system_disk={}",
        info.name,
        info.path.display(),
        info.size,
        info.logical,
        info.removable,
        info.system
    )
}

fn rr3_block_show(a: &Rr3Args, info: &Rr3BlockInfo) -> String {
    if a.has("--json") {
        rr3_block_json(info, json!({}))
    } else {
        rr3_block_text(info)
    }
}

fn rr3_block_checked(a: &Rr3Args, info: &Rr3BlockInfo, img: &str, len: u64) -> String {
    if a.has("--json") {
        rr3_block_json(
            info,
            json!({"check_only": true, "image": img, "image_size": len}),
        )
    } else {
        format!(
            "{}\n安全门 PASS（未写设备）: 镜像 {len}B <= 设备 {}B",
            rr3_block_text(info),
            info.size
        )
    }
}

fn rr3_block_write_out(a: &Rr3Args, info: &Rr3BlockInfo, img: &str) -> Result<String, Rr3Err> {
    if !a.has("--yes") {
        return Err(rr3_err(
            RR3_USAGE,
            "写设备需显式 --yes 确认（危险操作未确认即拒绝）",
            "先运行不带 --write 的预检；确认目标后加 --write --yes",
        ));
    }
    let (sha, n) = rr3_block_write(info, Path::new(img), 0, a.has("--allow-fixed"), true)?;
    if a.has("--json") {
        return Ok(rr3_block_json(
            info,
            json!({"written": true, "image": img, "bytes": n, "sha256": sha, "verify_readback": true}),
        ));
    }
    Ok(format!(
        "{}\n写入并读回校验 PASS: {n}B sha256={sha}",
        rr3_block_text(info)
    ))
}

pub fn rr3_cmd_block(a: &Rr3Args) -> Result<String, Rr3Err> {
    let info = rr3_block_probe(Path::new(a.req("--device")?), &Rr3SysView::default())?;
    let Some(img) = a.val("--image") else {
        return Ok(rr3_block_show(a, &info));
    };
    let len = std::fs::metadata(img)
        .map_err(|e| rr3_err(RR3_FLASH, format!("镜像不可读: {e}"), "检查镜像路径"))?
        .len();
    rr3_block_check(&info, len, a.has("--allow-fixed"))?;
    if !a.has("--write") {
        return Ok(rr3_block_checked(a, &info, img, len));
    }
    rr3_block_write_out(a, &info, img)
}
