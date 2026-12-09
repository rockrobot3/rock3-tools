#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# ci_steady.py —— 只读取数：把 CI 的 sim-chain 稳态摘要从 check-run 注解里捞出来。
#
# 为什么不读 job 日志：匿名读日志 403（已实证），注解是唯一无需凭据的通道。
# 判据口径：**取到数值才算绿**——找不到 check-run 或没有摘要注解都非 0 退出，
# 不拿"没查到"当"很健康"。
#
# 用法:
#   python3 rock3-tools/ci/audit/ci_steady.py                 # 本地 HEAD
#   python3 rock3-tools/ci/audit/ci_steady.py --head 835ab2f
#   python3 rock3-tools/ci/audit/ci_steady.py --repo owner/name
#   python3 rock3-tools/ci/audit/ci_steady.py --head <sha> --assert   # 叠加实时性判据
#   python3 rock3-tools/ci/audit/ci_steady.py --summary <file|->      # 判本地摘要（job 内硬门）
#
# 退出码: 0 = 打印到摘要（--assert/--summary 时且判据全过）; 1 = 有 check-run 但无摘要注解;
#         2 = API 不可读/无 check-run/摘要文件不可读; 3 = --assert/--summary 判据越界
#
# 阈值口径（2026-11-29 批361 定稿、批365 修正 log 判据）：`since_max`/`peak_max`
# ≤ 300ms（心跳周期 200ms 的 1.5×，看门狗的 30%——峰值越过即"心跳已延迟半个周期"），
# 积压丢帧/写超时/慢写恒 0；冷启动 ≤ 500ms。定稿依据 = 10 个 CI 拍实测
# since 198–200 / peak 201–202 / boot 56–62ms / wd_min 恒 1000：阈值取设计周期倍数
# 与观测 8–21× 余量，不把观测极值当阈值（否则一次抖动即假红）。缺键同判不达标，
# 不拿缺数当健康。
#
# `log_max_us` **只观测不判**（批365 根因）：峰值分布是双峰——正常拍 31–464µs，
# 共享 runner 磁盘抖动拍 27ms（2026-11-29 sim-chain 于 `dc50db72` 实测 27463µs 且
# slow=0、其余全绿）。它是单次落盘耗时峰值，噪声主导；且 >50ms 必然让 slow 计数
# 非零（慢写线 RR3_SINK_SLOW_US=50ms 已由 slow 执法），峰值判据与 slow 冗余。
# 10ms 硬门会把基础设施抖动判成产品退化——判据与被测对象错位，故移除；数值仍原样
# 回传注解，退化靠 slow 计数与人工读峰值。

import argparse
import json
import re
import subprocess
import sys
import urllib.error
import urllib.request

DEFAULT_REPO = "rockrobot3/rockrobot3"
JOB = "sim-chain"
TITLE_KEY = "稳态"
ASSERT_LIMITS = {
    "since_max": 300,
    "peak_max": 300,
    "fd": 0,
    "wr": 0,
    "slow": 0,
    "boot_max": 500,
}


def api(url):
    req = urllib.request.Request(url, headers={"Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=25) as r:
        return json.load(r)


def local_head():
    try:
        return subprocess.run(
            ["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=True
        ).stdout.strip()
    except Exception:
        return ""


def find_job(repo, head):
    doc = api(f"https://api.github.com/repos/{repo}/commits/{head}/check-runs?per_page=100")
    for c in doc.get("check_runs", []):
        if c.get("name") == JOB:
            return c
    return None


def annotations(repo, run_id):
    return api(f"https://api.github.com/repos/{repo}/check-runs/{run_id}/annotations")


def parse_metrics(message):
    """摘要注解 → {键: 整数}；`k=v` 片段里只取纯数字，`?` 等非数值跳过。"""
    out = {}
    for k, v in re.findall(r"([a-z_]+)=([0-9]+)", message):
        out[k] = int(v)
    return out


def assert_metrics(metrics):
    """按 ASSERT_LIMITS 逐键核对；缺键也算未达标（不拿缺数当健康）。"""
    fails = []
    for key, limit in ASSERT_LIMITS.items():
        if key not in metrics:
            fails.append(f"{key} 缺失")
        elif metrics[key] > limit:
            fails.append(f"{key}={metrics[key]} > {limit}")
    return fails


def assert_limits(hits):
    """注解列表 → (合并指标, 越界项)。"""
    metrics = {}
    for x in hits:
        metrics.update(parse_metrics(x.get("message") or ""))
    return metrics, assert_metrics(metrics)


def summary_mode(path):
    """判本地摘要文本（job 内硬门）：不读 API、不依赖注解上传时序。"""
    if path == "-":
        text = sys.stdin.read()
    else:
        try:
            with open(path, encoding="utf-8") as f:
                text = f.read()
        except OSError as e:
            print(f"ci_steady: 摘要文件不可读（{e}）", file=sys.stderr)
            return 2
    metrics = parse_metrics(text)
    fails = assert_metrics(metrics)
    print("ci_steady: " + " ".join(f"{k}={v}" for k, v in sorted(metrics.items())))
    if fails:
        print("ci_steady: 实时性判据越界：" + "；".join(fails), file=sys.stderr)
        return 3
    print("ci_steady: 实时性判据全过（定稿阈值）")
    return 0


def main():
    ap = argparse.ArgumentParser(description="读取 sim-chain 稳态摘要（check-run 注解，无需凭据）")
    ap.add_argument("--repo", default=DEFAULT_REPO)
    ap.add_argument("--head", default="")
    ap.add_argument("--assert", dest="do_assert", action="store_true", help="按定稿阈值判实时性")
    ap.add_argument("--summary", default="", help="判本地稳态摘要文件（- 读 stdin）")
    a = ap.parse_args()
    if a.summary:
        return summary_mode(a.summary)
    head = a.head or local_head()
    if not head:
        print("ci_steady: 不在 git 仓库内且未给 --head", file=sys.stderr)
        return 2
    try:
        job = find_job(a.repo, head)
        if job is None:
            print(f"ci_steady: {head[:7]} 上没有 {JOB} check-run（刚推送或未触发）", file=sys.stderr)
            return 2
        anns = annotations(a.repo, job["id"])
    except urllib.error.HTTPError as e:
        print(f"ci_steady: API 拒绝（HTTP {e.code}，匿名限额用尽或仓库不可读）", file=sys.stderr)
        return 2
    except Exception as e:
        print(f"ci_steady: API 请求失败（{e}）", file=sys.stderr)
        return 2
    hits = [x for x in anns if TITLE_KEY in (x.get("title") or "")]
    for x in hits:
        print(f"{x.get('annotation_level')}\t{x.get('message')}")
    if not hits:
        print(f"ci_steady: {JOB} 的 check-run {job['id']} 没有稳态摘要注解", file=sys.stderr)
        return 1
    if not a.do_assert:
        return 0
    _, fails = assert_limits(hits)
    if fails:
        print("ci_steady: 实时性判据越界：" + "；".join(fails), file=sys.stderr)
        return 3
    print("ci_steady: 实时性判据全过（定稿阈值）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
