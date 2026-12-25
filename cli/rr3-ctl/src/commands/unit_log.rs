// SPDX-License-Identifier: Apache-2.0
//! `logs --unit` / `logs --file` / `logs --audit`：直读日志与审计文件尾部（不走总线）。
//!
//! 与 rrd 的 `<socket>.log/<unit>.log`、`<socket>.log/rrd.log` 派生同源
//! （`rr3_unit_log_dir` 同一规则），补上"`logs` 只读 rrd 内存环、落盘面在文件里"
//! 的入口割裂：环容量只有装配单那 N 行，文件可到 2MiB×2 代且跨重启存活。
//!
//! 拆分动因：`commands/mod.rs` 已被 ⑯ 行数门（≥500 硬线）逼近，本面独立成文件；
//! 参数/名字门/尾部截取三层各自可测。

/// `logs --unit <name>`：读 per-unit 日志尾部；`logs --file`：读 rrd 自身落盘
/// 日志尾部（固定最近 50 行）；`logs --audit`：读审计尾（最近 200 条）。模块名
/// fail-closed 只认 `rr3-<小写字母>`（路径穿越防御）；形制三选一，多传/缺值/
/// 混搭一律拒并回显收到形制（一条文案同时点清两种手误，判定点只留一个）。
pub fn rr3_unit_log_tail(bus: &str, args: &[String]) -> Result<String, String> {
    let dir = std::path::PathBuf::from(format!("{bus}.log"));
    let parts: Vec<&str> = args.iter().map(String::as_str).collect();
    match parts.as_slice() {
        ["--audit"] => rr3_tail_audit(&dir.join("audit.jsonl")),
        ["--file"] => rr3_tail_file(&dir.join("rrd.log")),
        ["--unit", unit] => rr3_unit_tail(&dir, unit),
        _ => Err(format!(
            "logs 只认 --unit <name>、--file 或 --audit（三选一，--unit 后紧跟模块名；收到：{}）",
            args.join(" ")
        )),
    }
}

/// `--unit` 支路：名字门（路径穿越防御）通过才拼路径。
fn rr3_unit_tail(dir: &std::path::Path, unit: &str) -> Result<String, String> {
    if !rr3_unit_name_ok(unit) {
        return Err(format!("模块名非法 {unit}（只认 rr3-<小写字母>）"));
    }
    rr3_tail_file(&dir.join(format!("{unit}.log")))
}

/// 模块名规则（与 rrd 注册门 `^rr3-[a-z]+$` 同源）：拼路径前 fail-closed。
pub(super) fn rr3_unit_name_ok(name: &str) -> bool {
    name.strip_prefix("rr3-")
        .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_lowercase()))
}

/// 日志尾块上界（64 KiB，批828）：只取最近 50 行，读取量不由文件体量决定
/// （50 行 × 常见行长 ~80B 远小于此）；起点不在文件头时首行可能截断，丢弃。
const RR3_LOG_TAIL_MAX: u64 = 64 * 1024;

/// 读文件尾部 `max_lines` 行（有界尾块，起点不在文件头时丢残行）：统一脱敏，
/// 供 `logs --unit/--file` 与诊断包共用同一尾读语义。
pub(super) fn rr3_tail_lines(
    path: &std::path::Path,
    max_lines: usize,
    max_bytes: u64,
) -> Result<Vec<String>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = super::rr3_open_regular(path)?;
    let len = f.metadata().map_err(|e| rr3_tail_err(path, &e))?.len();
    let start = len.saturating_sub(max_bytes);
    let probe = start > 0;
    let read_from = start.saturating_sub(u64::from(probe));
    f.seek(SeekFrom::Start(read_from))
        .map_err(|e| rr3_tail_err(path, &e))?;
    let mut bytes = Vec::new();
    f.take(max_bytes.saturating_add(u64::from(probe)))
        .read_to_end(&mut bytes)
        .map_err(|e| rr3_tail_err(path, &e))?;
    // 读窗内被并发截断（POSIX 合法：fstat 与 read 间文件缩短）时读回 0 字节，
    // 探测字节缺席——按空体收场，不按索引切片 panic。
    let body = bytes.get(usize::from(probe)..).unwrap_or(&[]);
    let text = String::from_utf8_lossy(body);
    let mut all: Vec<&str> = text.lines().collect();
    if probe & (bytes.first() != Some(&b'\n')) & !all.is_empty() {
        all.remove(0);
    }
    let tail = &all[all.len().saturating_sub(max_lines)..];
    Ok(tail
        .iter()
        .map(|line| rr_ipc::rr3_redact_secrets(line))
        .collect())
}

/// 审计尾（S37）：读 `<socket>.log/audit.jsonl` 最近 200 行，与诊断包同脱敏口径
fn rr3_tail_audit(path: &std::path::Path) -> Result<String, String> {
    let lines = rr3_tail_lines(path, 200, RR3_LOG_TAIL_MAX)?;
    if lines.is_empty() {
        return Ok(format!(
            "来源：落盘 {}（最近 200 条审计；无记录）",
            path.display()
        ));
    }
    Ok(format!(
        "来源：落盘 {}（最近 200 条审计）\n{}",
        path.display(),
        lines.join("\n")
    ))
}

/// 读文件尾部 50 行：先定位尾块再读，不整读（per-unit 文件可跨重启存活）。
fn rr3_tail_file(path: &std::path::Path) -> Result<String, String> {
    let lines = rr3_tail_lines(path, 50, RR3_LOG_TAIL_MAX)?;
    let tail = lines.join("\n");
    // 来源行（批1210）：读的是**落盘**面还是内存环，输出的第一行必须自己说清——
    // 现场最常见的误解是"日志怎么少了前几行"（其实是环容量/重启），不标来源就得分不清。
    if tail.is_empty() {
        return Ok(format!(
            "来源：落盘 {}（最近 50 行，跨重启存活）\n（该文件无内容）",
            path.display()
        ));
    }
    Ok(format!(
        "来源：落盘 {}（最近 50 行，跨重启存活）\n{tail}",
        path.display()
    ))
}

/// 尾读失败文案（模块未起过 / 路径指错两类嫌疑一并点名）。
fn rr3_tail_err(path: &std::path::Path, e: &std::io::Error) -> String {
    format!(
        "读 {} 失败: {e}（模块未起过 / --bus-path 指向的实例不对）",
        path.display()
    )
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
        // 批1196：`--unit` 没值 与 把模块名当位置参敲 都要点名合法形制并回显收到什么
        let miss = rr3_unit_log_tail("/tmp/x.sock", &["--unit".to_string()]).unwrap_err();
        assert!(
            miss.contains("只认 --unit <name>、--file 或 --audit"),
            "{miss}"
        );
        assert!(miss.contains("收到：--unit"), "未回显收到的形制：{miss}");
        let shape = rr3_unit_log_tail("/tmp/x.sock", &["rr3-sense".to_string()]).unwrap_err();
        assert!(
            shape.contains("只认 --unit <name>、--file 或 --audit"),
            "{shape}"
        );
        assert!(
            shape.contains("收到：rr3-sense"),
            "未回显收到的形制：{shape}"
        );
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

    /// 悬空 `--unit`（给了 flag 没给值）同样算"同时给"：互斥判定只看 flag 在不在，
    /// 不得因取不到值就放行去读 audit/rrd.log。
    #[test]
    fn dangling_unit_still_exclusive() {
        let audit = vec!["--audit".to_string(), "--unit".to_string()];
        let e = rr3_unit_log_tail("/tmp/x.sock", &audit).unwrap_err();
        assert!(e.contains("三选一"), "audit 与悬空 --unit 应拒: {e}");
        let file = vec!["--file".to_string(), "--unit".to_string()];
        let e = rr3_unit_log_tail("/tmp/x.sock", &file).unwrap_err();
        assert!(e.contains("三选一"), "file 与悬空 --unit 应拒: {e}");
        for junk in [
            vec!["--audit".to_string(), "--bogus".to_string()],
            vec![
                "--unit".to_string(),
                "rr3-sense".to_string(),
                "--bogus".to_string(),
            ],
            vec!["--file".to_string(), "--bogus".to_string()],
        ] {
            let e = rr3_unit_log_tail("/tmp/x.sock", &junk).unwrap_err();
            assert!(
                e.contains("三选一") && e.contains("--bogus"),
                "多传参数不得静默吞掉: {e}"
            );
        }
    }

    #[test]
    fn file_tail_reads_rrd_log() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-filelog-{}", std::process::id()));
        let bus = dir.join("rr3-x.sock");
        let logdir = dir.join("rr3-x.sock.log");
        std::fs::create_dir_all(&logdir).unwrap();
        std::fs::write(logdir.join("rrd.log"), "rrd: a\nrrd: b\n").unwrap();
        let got = rr3_unit_log_tail(bus.to_str().unwrap(), &["--file".to_string()]).unwrap();
        assert!(
            got.starts_with("来源：落盘 ") && got.contains("rrd: a\nrrd: b"),
            "直读 rrd 自身落盘日志尾部，且首行标出「落盘」来源（批1210）：{got}"
        );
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
    fn audit_tail_reads_masked() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-auditlog-{}", std::process::id()));
        let bus = dir.join("rr3-x.sock");
        let logdir = dir.join("rr3-x.sock.log");
        std::fs::create_dir_all(&logdir).unwrap();
        std::fs::write(
            logdir.join("audit.jsonl"),
            "{\"method\":\"rr3.ctl.ota\",\"detail\":\"token=abc\"}\n",
        )
        .unwrap();
        let got = rr3_unit_log_tail(bus.to_str().unwrap(), &["--audit".to_string()]).unwrap();
        assert!(
            got.contains("最近 200 条审计")
                && got.contains("token=***")
                && !got.contains("token=abc"),
            "审计尾直读并脱敏：{got}"
        );
        let mixed = vec!["--audit".to_string(), "--file".to_string()];
        assert!(
            rr3_unit_log_tail(bus.to_str().unwrap(), &mixed).is_err(),
            "--audit 与 --file 同时给应 fail-closed"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unit_tail_last_lines() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-unitlog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rr3-sense.log");
        std::fs::write(&path, "a\nb\nc\nd\ne\n").unwrap();
        assert!(
            rr3_tail_file(&path).unwrap().ends_with("\na\nb\nc\nd\ne"),
            "末行内容不变，来源行只占首行"
        );
        assert!(rr3_tail_file(&dir.join("rr3-absent.log")).is_err());
        let miss = rr3_tail_file(&dir.join("rr3-absent.log")).unwrap_err();
        assert!(
            miss.contains("rr3-absent.log"),
            "缺日志归因须带路径（现场知道找的是哪个文件）: {miss}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 尾块带上界（批828）：超 64 KiB 的文件只读尾块，首行残行丢弃，末 50 行完整
    #[test]
    fn tail_block_capped() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-biglog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.log");
        let mut text = "x".repeat((RR3_LOG_TAIL_MAX + 10) as usize);
        text.push('\n');
        for i in 0..60 {
            text.push_str(&format!("line{i}\n"));
        }
        std::fs::write(&path, &text).unwrap();
        let got = rr3_tail_file(&path).unwrap();
        let lines: Vec<&str> = got.lines().collect();
        assert!(
            lines[0].starts_with("来源：落盘 "),
            "首行是来源行：{}",
            lines[0]
        );
        let body = &lines[1..];
        assert_eq!(body.len(), 50, "只留末 50 行");
        assert_eq!(body[0], "line10", "最旧 10 行被截掉");
        assert_eq!(body[49], "line59");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 切点恰落在行首（前一字节是换行）时首行完整，不得当残行丢掉。
    #[test]
    fn tail_boundary_keeps_line() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-tailb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.log");
        std::fs::write(&path, "aaa\nbbb\n").unwrap();
        let got = rr3_tail_lines(&path, 50, 4).unwrap();
        assert_eq!(
            got,
            vec!["bbb".to_string()],
            "切点在换行后不得把完整首行当残行丢弃"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 日志路径为非普通文件（FIFO）时须立即拒，不得阻塞 CLI/diag。
    #[cfg(unix)]
    #[test]
    fn fifo_log_rejected() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-fifolog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("rrd.log");
        let ok = std::process::Command::new("mkfifo")
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let path = p.clone();
        std::thread::spawn(move || {
            let _ = tx.send(rr3_tail_lines(&path, 50, RR3_LOG_TAIL_MAX));
        });
        let got = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("FIFO 日志不得阻塞读取");
        let e = got.expect_err("FIFO 必须拒读");
        assert!(e.contains("不是普通文件"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 日志/令牌路径为符号链接时须拒：不得读穿到链接目标（令牌面尤其敏感）。
    #[cfg(unix)]
    #[test]
    fn symlink_log_rejected() {
        let dir = std::env::temp_dir().join(format!("rr3-ctl-linklog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("victim.txt");
        std::fs::write(&target, "secret\n").unwrap();
        let link = dir.join("rrd.log");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let e = rr3_tail_lines(&link, 50, RR3_LOG_TAIL_MAX).expect_err("符号链接必须拒读");
        assert!(e.contains("不是普通文件"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
