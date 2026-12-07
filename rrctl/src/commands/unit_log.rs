// SPDX-License-Identifier: Apache-2.0
//! `logs --unit` / `logs --file`：直读日志文件尾部（不走总线）。
//!
//! 与 rrd 的 `<socket>.log/<unit>.log`、`<socket>.log/rrd.log` 派生同源
//! （`rr3_unit_log_dir` 同一规则），补上"`logs` 只读 rrd 内存环、落盘面在文件里"
//! 的入口割裂：环容量只有装配单那 N 行，文件可到 2MiB×2 代且跨重启存活。
//!
//! 拆分动因：`commands/mod.rs` 已被 ⑯ 行数门（≥500 硬线）逼近，本面独立成文件；
//! 参数/名字门/尾部截取三层各自可测。

/// `logs --unit <name>`：读 per-unit 日志尾部；`logs --file`：读 rrd 自身落盘
/// 日志尾部（固定最近 50 行）。模块名 fail-closed 只认 `rr3-<小写字母>`
/// （路径穿越防御）；`--file` 与 `--unit` 二选一，同时给即拒。
pub fn rr3_unit_log_tail(bus: &str, args: &[String]) -> Result<String, String> {
    let dir = std::path::PathBuf::from(format!("{bus}.log"));
    if args.iter().any(|a| a == "--file") {
        if rr3_arg(args, "--unit").is_some() {
            return Err("logs --file 与 --unit 二选一".to_string());
        }
        return rr3_tail_file(&dir.join("rrd.log"));
    }
    let unit = rr3_arg(args, "--unit").ok_or("logs --unit <name>：缺模块名")?;
    if !rr3_unit_name_ok(unit) {
        return Err(format!("模块名非法 {unit}（只认 rr3-<小写字母>）"));
    }
    rr3_tail_file(&dir.join(format!("{unit}.log")))
}

/// `--flag` 后面的值（缺 flag 或缺值 = None）。
fn rr3_arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).map(String::as_str)
}

/// 模块名规则（与 rrd 注册门 `^rr3-[a-z]+$` 同源）：拼路径前 fail-closed。
fn rr3_unit_name_ok(name: &str) -> bool {
    name.strip_prefix("rr3-")
        .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase()))
}

/// 读文件尾部 50 行：一次读入后按行切片（per-unit 文件有轮转上界，量级 MB）。
fn rr3_tail_file(path: &std::path::Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        format!(
            "读 {} 失败: {e}（模块未起过 / --bus-path 指向的实例不对）",
            path.display()
        )
    })?;
    let all: Vec<&str> = text.lines().collect();
    let tail = all[all.len().saturating_sub(50)..].join("\n");
    if tail.is_empty() {
        return Ok(format!("（{} 无内容）", path.display()));
    }
    Ok(tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_fail_closed() {
        assert!(rr3_unit_name_ok("rr3-sense"));
        assert!(rr3_unit_name_ok("rr3-brain"));
        for bad in [
            "",
            "rr3-",
            "rr3-Sense",
            "rr3-a1",
            "../etc/passwd",
            "rr3-sense/x",
            "rrd",
        ] {
            assert!(!rr3_unit_name_ok(bad), "{bad} 应被拒");
        }
    }

    #[test]
    fn unit_arg_miss_rej() {
        assert!(
            rr3_unit_log_tail("/tmp/x.sock", &[]).is_err(),
            "缺 --unit 应拒"
        );
        let bad = vec!["--unit".to_string(), "../x".to_string()];
        assert!(
            rr3_unit_log_tail("/tmp/x.sock", &bad).is_err(),
            "非法名应拒"
        );
    }

    #[test]
    fn file_tail_reads_rrd_log() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-filelog-{}", std::process::id()));
        let bus = dir.join("rr3-x.sock");
        let logdir = dir.join("rr3-x.sock.log");
        std::fs::create_dir_all(&logdir).unwrap();
        std::fs::write(logdir.join("rrd.log"), "rrd: a\nrrd: b\n").unwrap();
        let got = rr3_unit_log_tail(bus.to_str().unwrap(), &["--file".to_string()]).unwrap();
        assert_eq!(got, "rrd: a\nrrd: b", "直读 rrd 自身落盘日志尾部");
        let both = vec![
            "--file".to_string(),
            "--unit".to_string(),
            "rr3-sense".to_string(),
        ];
        assert!(
            rr3_unit_log_tail(bus.to_str().unwrap(), &both).is_err(),
            "--file 与 --unit 同时给应 fail-closed"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unit_tail_last_lines() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-unitlog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rr3-sense.log");
        std::fs::write(&path, "a\nb\nc\nd\ne\n").unwrap();
        assert_eq!(rr3_tail_file(&path).unwrap(), "a\nb\nc\nd\ne");
        assert!(rr3_tail_file(&dir.join("rr3-absent.log")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
