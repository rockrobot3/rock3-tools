#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""esp 逐档耗时读口（批739）：从 platforms 两个 esp32-gates 作业的
`esp-build-time` 注解取回逐档数据（job 日志匿名 403，注解是唯一公开面）。

用法：
  esp_times.py --run <id>    # 已知 run id
  esp_times.py --head <sha>  # 按 head 查最近一次 platforms run
  esp_times.py --self-test

缓存：`$TMPDIR/rr3-ci-esp-times/<run>.txt`，1 小时内复用（timings 稳定；
巡检重复读零额外请求）。纯 stdlib、匿名只读，不需要 token。
"""

import json
import os
import pathlib
import sys
import time
import urllib.error
import urllib.request

API = "https://api.github.com/repos/rockrobot3/rockrobot3"
HEAD = {"Accept": "application/vnd.github+json", "User-Agent": "rr3-esp-times"}
TTL_S = 3600


def _get(url):
    req = urllib.request.Request(url, headers=HEAD)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        detail = e.read().decode("utf-8", "replace")[:200]
        raise RuntimeError(f"HTTP {e.code}: {detail}") from e
    except urllib.error.URLError as e:
        raise RuntimeError(str(e.reason)) from e


def pick_jobs(jobs):
    """只收带 check_run_url 的 esp32-gates 腿（其余作业没有注解面）。"""
    return [j for j in jobs
            if str(j.get("name", "")).startswith("esp32-gates") and j.get("check_run_url")]


def extract(annotations):
    """注解列表 → 逐档消息（只认标题 esp-build-time）。"""
    return [str(a.get("message", "")).strip() for a in annotations
            if "esp-build-time" in str(a.get("title", ""))]


def _run_id(head):
    doc = _get(f"{API}/actions/workflows/platforms.yml/runs?head_sha={head}&per_page=1")
    runs = doc.get("workflow_runs") or []
    if not runs:
        raise RuntimeError(f"head {head[:8]} 无 platforms run")
    return runs[0]["id"]


def _cache_path(rid):
    d = pathlib.Path(os.environ.get("TMPDIR", "/tmp")) / "rr3-ci-esp-times"
    d.mkdir(parents=True, exist_ok=True)
    return d / f"{rid}.txt"


def collect(rid):
    """取一个 run 的 esp 逐档行；返回 (文本, 是否缓存命中)。"""
    cache = _cache_path(rid)
    if cache.is_file() and time.time() - cache.stat().st_mtime < TTL_S:
        return cache.read_text(encoding="utf-8"), True
    jobs = _get(f"{API}/actions/runs/{rid}/jobs?per_page=100").get("jobs", [])
    lines = []
    for job in pick_jobs(jobs):
        for msg in extract(_get(job["check_run_url"] + "/annotations")):
            lines.append(f"{job['name']} :: {msg}")
    text = "\n".join(lines)
    if lines:
        cache.write_text(text + "\n", encoding="utf-8")
    return text, False


def _self_test():
    jobs = [
        {"name": "esp32-gates / A", "check_run_url": "u"},
        {"name": "cross / x"},
        {"name": "esp32-gates / B"},
    ]
    got_jobs = [j["name"] for j in pick_jobs(jobs)]
    ann = [
        {"title": "esp-build-time", "message": "m"},
        {"title": "other", "message": "x"},
    ]
    ok1 = got_jobs == ["esp32-gates / A"]
    ok2 = extract(ann) == ["m"]
    print(("PASS  " if ok1 else "FAIL  ") + "esp_times/作业筛选（须带注解面）")
    print(("PASS  " if ok2 else "FAIL  ") + "esp_times/注解筛选")
    return 0 if ok1 and ok2 else 1


def main():
    args = sys.argv[1:]
    if "--self-test" in args:
        return _self_test()
    rid = args[args.index("--run") + 1] if "--run" in args else None
    if not rid and "--head" in args:
        rid = _run_id(args[args.index("--head") + 1])
    if not rid:
        print("用法: esp_times.py --run <id> | --head <sha> | --self-test", file=sys.stderr)
        return 2
    try:
        text, cached = collect(rid)
    except RuntimeError as e:
        print(f"FAIL  {e}", file=sys.stderr)
        return 1
    print(text or "（该 run 无 esp-build-time 注解）")
    if cached:
        print("# 缓存命中（1 小时内）", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
