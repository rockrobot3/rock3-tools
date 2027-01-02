// SPDX-License-Identifier: Apache-2.0
//! 进程树资源采样（F2）：Linux `/proc` 读 RSS/线程/打开 fd，供 sim 稳态与装配演练入基线。

/// 一次进程树资源快照（RSS 合计 KB、线程合计、打开 fd 合计）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rr3ResSnap {
    pub(crate) rss_kb: u64,
    pub(crate) threads: u64,
    pub(crate) fds: u64,
}

impl Rr3ResSnap {
    /// 并入聚合：逐项取峰值（资源基线盯最坏占用）。
    pub(crate) fn rr3_merge(&mut self, o: Self) {
        self.rss_kb = self.rss_kb.max(o.rss_kb);
        self.threads = self.threads.max(o.threads);
        self.fds = self.fds.max(o.fds);
    }
}

/// 解析 `/proc/<pid>/status`：只看 `VmRSS:` 与 `Threads:` 两行（缺行按 0）。
#[cfg(target_os = "linux")]
fn rr3_status_parse(text: &str) -> (u64, u64) {
    let mut rss = 0;
    let mut thr = 0;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("VmRSS:") {
            rss = rr3_first_num(v);
        } else if let Some(v) = line.strip_prefix("Threads:") {
            thr = rr3_first_num(v);
        }
    }
    (rss, thr)
}

/// 取字段首段十进制数（解析失败按 0）。
pub(crate) fn rr3_first_num(v: &str) -> u64 {
    v.split_whitespace()
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

/// 读 `/proc/<pid>/stat` 的父 pid（comm 可能含空格，按最后一个 `)` 切）。
#[cfg(target_os = "linux")]
fn rr3_ppid_of(pid: u32) -> Option<u32> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let tail = s.rsplit_once(')')?.1;
    tail.split_whitespace().nth(1)?.parse().ok()
}

/// `/proc` 全量父子边（pid 不可解析项跳过；不可读回空表）。
#[cfg(target_os = "linux")]
fn rr3_proc_edges() -> Vec<(u32, u32)> {
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<u32>().ok())
        .filter_map(|pid| rr3_ppid_of(pid).map(|pp| (pp, pid)))
        .collect()
}

/// 进程树展开（根 + 全部后代，防 fs 环按已见去重）。
#[cfg(target_os = "linux")]
fn rr3_tree(roots: &[u32]) -> Vec<u32> {
    let edges = rr3_proc_edges();
    let mut out: Vec<u32> = Vec::new();
    for &r in roots {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        i += 1;
        let next: Vec<u32> = edges
            .iter()
            .filter(|(pp, ch)| *pp == p && !out.contains(ch))
            .map(|(_, ch)| *ch)
            .collect();
        out.extend(next);
    }
    out
}

/// 采样给定根进程及其全部后代的资源合计（Linux；非 Linux 返回空快照）。
#[cfg(target_os = "linux")]
pub(crate) fn rr3_res_sample(roots: &[u32]) -> Rr3ResSnap {
    let mut snap = Rr3ResSnap::default();
    for pid in rr3_tree(roots) {
        if let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/status")) {
            let (rss, thr) = rr3_status_parse(&text);
            snap.rss_kb += rss;
            snap.threads += thr;
        }
        if let Ok(rd) = std::fs::read_dir(format!("/proc/{pid}/fd")) {
            snap.fds += rd.count() as u64;
        }
    }
    snap
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn rr3_res_sample(_roots: &[u32]) -> Rr3ResSnap {
    Rr3ResSnap::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_parse_fields() {
        let text = "Name:\tx\nVmRSS:\t  1234 kB\nThreads:\t3\n";
        #[cfg(target_os = "linux")]
        assert_eq!(rr3_status_parse(text), (1234, 3));
        assert_eq!(rr3_first_num("42 kB"), 42);
        assert_eq!(rr3_first_num("? kB"), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sample_self_tree() {
        let snap = rr3_res_sample(&[std::process::id()]);
        assert!(snap.rss_kb > 0 && snap.threads >= 1, "{snap:?}");
        assert!(snap.fds > 0, "{snap:?}");
    }
}
