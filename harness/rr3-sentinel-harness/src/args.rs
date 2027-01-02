// SPDX-License-Identifier: Apache-2.0
//! 命令行参数：设备必给、拍数缺省 8、证据路径可选。

/// 命令行参数：设备必给（缺即按用法退 2），拍数缺省 8（给了须 ≥1 整数），证据路径可选；
/// 多余位置参数点名退 2（不静默忽略拼写错误）。
pub(super) fn rr3_args(args: &[String]) -> (String, usize, Option<String>) {
    if let Err(e) = rr3_extra_ok(args) {
        eprintln!("rr3-sentinel-harness: {e}");
        rr3_usage();
    }
    let Some(device) = args.get(1) else {
        rr3_usage();
    };
    let beats = match rr3_beats_arg(args.get(2)) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("rr3-sentinel-harness: {e}");
            rr3_usage();
        }
    };
    (device.clone(), beats, args.get(3).cloned())
}

/// 多余位置参数门（第 4 个之后一律点名拒，不静默忽略拼写错误）。
pub(super) fn rr3_extra_ok(args: &[String]) -> Result<(), String> {
    if args.len() > 4 {
        return Err(format!("多余位置参数: {}", args[4..].join(" ")));
    }
    Ok(())
}

/// 用法行 + 退出 2（环境性/用法错误）。
fn rr3_usage() -> ! {
    eprintln!("用法: rr3-sentinel-harness <串口设备> [拍数，缺省 8] [证据文件路径（C12 三样）]");
    std::process::exit(2);
}

/// 拍数参数：缺省 8；给了必须是 ≥1 的十进制整数（类型错不静默回落缺省）。
pub(super) fn rr3_beats_arg(raw: Option<&String>) -> Result<usize, String> {
    let Some(s) = raw else {
        return Ok(8);
    };
    let n: usize = s
        .parse()
        .map_err(|_| format!("拍数非法: {s:?}（须 ≥1 整数）"))?;
    if n == 0 {
        return Err("拍数须 ≥1".to_string());
    }
    Ok(n)
}
