// SPDX-License-Identifier: Apache-2.0
//! CLI 参数解析（S42-1）：值参数/布尔参数显式白名单，未知参数 fail-closed。

use crate::err::{rr3_err, Rr3Err, RR3_USAGE};

const VALUE_FLAGS: [&str; 23] = [
    "--artifact",
    "--image",
    "--target",
    "--mode",
    "--pubkey",
    "--report",
    "--timeout",
    "--baud",
    "--host",
    "--out",
    "--from",
    "--sku",
    "--sn",
    "--fields",
    "--port",
    "--backup",
    "--device",
    "--current-version",
    "--size",
    "--channel",
    "--profile",
    "--bundle",
    "--root",
];

const BOOL_FLAGS: [&str; 10] = [
    "--json",
    "--check-only",
    "--yes",
    "--write",
    "--allow-fixed",
    "--dry-run",
    "--erase",
    "--smoke",
    "--insecure-skip-verify",
    "--help",
];

#[derive(Debug, Default)]
pub struct Rr3Args {
    pub cmd: Option<String>,
    pub flags: Vec<(String, String)>,
    pub rest: Vec<String>,
}

impl Rr3Args {
    pub fn has(&self, key: &str) -> bool {
        self.flags.iter().any(|(k, _)| k == key)
    }

    pub fn val(&self, key: &str) -> Option<&str> {
        self.flags
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn req(&self, key: &str) -> Result<&str, Rr3Err> {
        self.val(key).ok_or_else(|| {
            rr3_err(
                RR3_USAGE,
                format!("缺少必需参数 {key}"),
                "运行 `rr3-flash --help` 查看命令用法",
            )
        })
    }
}

pub fn rr3_parse(argv: &[String]) -> Result<Rr3Args, Rr3Err> {
    let mut out = Rr3Args::default();
    let mut i = 0;
    while i < argv.len() {
        i = rr3_parse_one(argv, i, &mut out)?;
    }
    Ok(out)
}

/// 是否是 rr3-flash 已知参数（值参数或布尔开关）：用于缺值判定。
fn rr3_known_flag(raw: &str) -> bool {
    VALUE_FLAGS
        .iter()
        .chain(BOOL_FLAGS.iter())
        .any(|f| *f == raw)
}

fn rr3_parse_one(argv: &[String], i: usize, out: &mut Rr3Args) -> Result<usize, Rr3Err> {
    let a = &argv[i];
    rr3_dup_guard(out, a)?;
    if VALUE_FLAGS.contains(&a.as_str()) {
        return rr3_take_val(argv, i, a, out);
    }
    if BOOL_FLAGS.contains(&a.as_str()) {
        out.flags.push((a.clone(), String::new()));
        return Ok(i + 1);
    }
    rr3_take_pos(i, a, out)
}

fn rr3_dup_guard(out: &Rr3Args, a: &str) -> Result<(), Rr3Err> {
    if out.has(a) && rr3_known_flag(a) {
        return Err(rr3_err(
            RR3_USAGE,
            format!("参数 {a} 重复"),
            "同一参数只给一次，避免脚本拼接时静默取错值",
        ));
    }
    Ok(())
}

fn rr3_take_val(argv: &[String], i: usize, a: &str, out: &mut Rr3Args) -> Result<usize, Rr3Err> {
    let Some(v) = argv
        .get(i + 1)
        .filter(|v| !v.is_empty() && !v.starts_with("--"))
    else {
        return Err(rr3_err(
            RR3_USAGE,
            format!("{a} 缺参数值"),
            "值参数后必须紧跟参数值",
        ));
    };
    out.flags.push((a.to_owned(), v.clone()));
    Ok(i + 2)
}

fn rr3_take_pos(i: usize, a: &str, out: &mut Rr3Args) -> Result<usize, Rr3Err> {
    if a.starts_with("--") {
        return Err(rr3_err(
            RR3_USAGE,
            format!("未知参数 {a}"),
            "运行 `rr3-flash --help` 查看可用参数",
        ));
    }
    if out.cmd.is_none() {
        out.cmd = Some(a.to_owned());
    } else {
        out.rest.push(a.to_owned());
    }
    Ok(i + 1)
}

/// 危险写设备确认门：缺 `--yes` 一律 usage 拒（文案与提示由调用方给）。
pub(crate) fn rr3_need_yes(a: &Rr3Args, what: &str, hint: &str) -> Result<(), Rr3Err> {
    if a.has("--yes") {
        return Ok(());
    }
    Err(rr3_err(RR3_USAGE, format!("{what}需显式 --yes 确认"), hint))
}
