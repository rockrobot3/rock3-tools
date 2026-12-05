#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""GitHub Actions 缓存预算判据（批694）：把"预算还剩多少、哪条在占位"打成一行。

公开仓的 `/actions/caches` 匿名可读（200），但预算打满（GitHub 默认 10 GB）后
新缓存会**静默**写入失败：构建退化为冷编，run 仍是绿的，唯一症状是"这拍怎么
突然慢了"。本模块只做判读与渲染；取数与失败显形在 bash 侧
（`lib/ci_status_notes.sh` 的 `cache_note`）。

分族按缓存键前缀，不猜用途：esp 工具链是唯一的大头（单族能解释九成占用），
其余各成一族——把诊断信息留在行内，不塞进一个"其他"。
"""

import json
import sys
from datetime import datetime, timezone

# GitHub 公开仓软预算（超限不报错，只按最近访问时间驱逐）。
BUDGET_GB = 10.0
# 告警线：留一成余量给"新键首次写入"，避免正好卡在满额时静默失败。
WARN_PCT = 90.0
# 键名在行内的显示宽度（长的哈希尾巴对诊断无益，族名+版本才是要看的）。
KEY_SHOW = 48


def _family(key):
    """缓存键 → 族（`esp` 或前缀族）；未识别的一律 `其他`，不硬塞。"""
    if "esp" in key:
        return "esp"
    if key.startswith("v0-rust"):
        return "rust"
    if key.startswith("apt"):
        return "apt"
    if key.startswith("docker.io"):
        return "docker"
    return "其他"


def _age_days(stamp, now):
    """ISO8601 → 天数；缺值/坏值回 None（调用方据此不渲染"最旧"段，不猜）。"""
    if not stamp:
        return None
    try:
        at = datetime.fromisoformat(stamp.replace("Z", "+00:00"))
    except ValueError:
        return None
    if at.tzinfo is None:
        at = at.replace(tzinfo=timezone.utc)
    return max(0, (now - at).days)


def _families(caches):
    """按族聚合占用（GB），降序——行内先看大头。"""
    fam = {}
    for c in caches:
        name = _family(str(c.get("key", "")))
        fam[name] = fam.get(name, 0.0) + c.get("size_in_bytes", 0) / 1e9
    return sorted(fam.items(), key=lambda kv: -kv[1])


def _oldest(caches):
    """末次访问最早的一条（空表回 None）。"""
    return min(caches, key=lambda c: c.get("last_accessed_at") or "", default=None)


def summarize(doc, budget_gb=BUDGET_GB, now=None):
    """缓存响应 → 判读结果（纯函数；自检直接调，不触网）。"""
    now = now or datetime.now(timezone.utc)
    caches = doc.get("actions_caches") or []
    total = sum(c.get("size_in_bytes", 0) for c in caches) / 1e9
    oldest = _oldest(caches)
    return {
        "n": len(caches),
        "truncated": doc.get("total_count", len(caches)) > len(caches),
        "total": total,
        "budget": budget_gb,
        "pct": 100.0 * total / budget_gb if budget_gb else 0.0,
        "families": _families(caches),
        "oldest_key": str(oldest.get("key", ""))[:KEY_SHOW] if oldest else "",
        "oldest_days": _age_days(oldest.get("last_accessed_at"), now) if oldest else None,
    }


def render(s):
    """判读结果 → 巡检行（一到两行；第二行只在越过告警线时出现）。"""
    if not s["n"]:
        return ["CACHE  预算 0.00/%g GB（无缓存条目）" % s["budget"]]
    parts = " / ".join("%s %.2f" % (k, v) for k, v in s["families"])
    line = "CACHE  %.2f/%g GB（%s）" % (s["total"], s["budget"], parts)
    if s["oldest_days"] is not None:
        line += "最旧未访问 %d 天：%s" % (s["oldest_days"], s["oldest_key"])
    if s["truncated"]:
        line += "（仅统计最近 %d 条）" % s["n"]
    out = [line]
    if s["pct"] >= WARN_PCT:
        out.append(
            "CACHE  预算 %.0f%% ≥ %.0f%%——新缓存会被静默驱逐（构建退化为冷编，run 仍绿）；"
            "先清陈旧大键（本行只诊断，不改退出码）" % (s["pct"], WARN_PCT)
        )
    return out


def _self_test():
    """纯判据自检：分族、告警线、坏时间戳、空表四例（不触网）。"""
    now = datetime(2026, 12, 6, tzinfo=timezone.utc)
    ok = 0

    def check(name, cond):
        nonlocal ok
        print(("PASS  " if cond else "FAIL  ") + "ci_cache/" + name)
        ok += 0 if cond else 1

    big = {
        "total_count": 3,
        "actions_caches": [
            {"key": "esp-ubuntu24-esp32s3-v0.17.1", "size_in_bytes": 3_000_000_000,
             "last_accessed_at": "2026-12-05T00:00:00Z"},
            {"key": "v0-rust-gate-Linux-x64", "size_in_bytes": 500_000_000,
             "last_accessed_at": "2026-12-02T00:00:00Z"},
            {"key": "apt-v1-Linux-apt-riscv", "size_in_bytes": 100_000_000,
             "last_accessed_at": "2026-12-04T00:00:00Z"},
        ],
    }
    s = summarize(big, now=now)
    check("分族与总计", abs(s["total"] - 3.6) < 1e-6 and s["families"][0][0] == "esp")
    check("最旧项取最早访问", s["oldest_days"] == 4 and "v0-rust-gate" in s["oldest_key"])
    check("常态不告警", len(render(s)) == 1)
    hot = dict(big, actions_caches=[dict(c, size_in_bytes=5_000_000_000) for c in big["actions_caches"]])
    warn = render(summarize(hot, now=now))
    check("越线告警", len(warn) == 2 and "静默驱逐" in warn[1])
    bad = summarize({"actions_caches": [{"key": "x", "size_in_bytes": 1, "last_accessed_at": "坏值"}]}, now=now)
    check("坏时间戳不猜", bad["oldest_days"] is None and len(render(bad)) == 1)
    empty = summarize({"total_count": 0, "actions_caches": []}, now=now)
    check("空表明说", "无缓存条目" in render(empty)[0])
    return 0 if ok == 0 else 1


def main():
    if len(sys.argv) == 2 and sys.argv[1] == "--self-test":
        return _self_test()
    if len(sys.argv) != 2:
        print("用法: ci_cache.py <caches.json> | --self-test", file=sys.stderr)
        return 2
    try:
        with open(sys.argv[1], encoding="utf-8") as fh:
            doc = json.load(fh)
    except (OSError, ValueError) as err:
        print("ci_cache: 缓存响应不可解析（%s）" % err, file=sys.stderr)
        return 2
    for line in render(summarize(doc)):
        print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
