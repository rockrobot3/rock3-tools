#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""GitHub Actions 缓存预算判据（批694）：把"预算还剩多少、哪条在占位"打成一行。

公开仓的 `/actions/caches` 匿名可读（200），但预算打满（GitHub 默认 10 GB）后
新缓存会**静默**写入失败：构建退化为冷编，run 仍是绿的，唯一症状是"这拍怎么
突然慢了"。本模块只做判读与渲染；取数与失败显形在 bash 侧
（`lib/ci_status_notes.sh` 的 `cache_note`）。

分族按缓存键前缀，不猜用途：esp 工具链是唯一的大头（单族能解释九成占用），
其余各成一族——把诊断信息留在行内，不塞进一个"其他"。

除"总量越 90%"外还判**换代写窗口**（批783）：余量小于现存最大单键时，换代新键
写入会瞬时越预算，GitHub 按最近访问 LRU 驱逐——可能把仍在用的族误伤，而这一拍
的 run 照样是绿的。两种风险分开说，越线行负责前者，余量行负责后者。
"""

import json
import sys
from datetime import datetime, timezone

# GitHub 公开仓软预算（超限不报错，只按最近访问时间驱逐）。
BUDGET_GB = 10.0
# 告警线：留一成余量给"新键首次写入"，避免正好卡在满额时静默失败。
WARN_PCT = 90.0
# 驱逐线：超过 N 天未访问的缓存由 GitHub 自动清理（不占写入失败判定）。
EVICT_DAYS = 7
# 键名在行内的显示宽度（长的哈希尾巴对诊断无益，族名+版本才是要看的）。
KEY_SHOW = 48

# 键前缀 → 族（按序匹配，先具体后泛化）。前缀表比"键里含 esp"精确：`cargo-esp-…`
# 是 crates 注册表，与 2.7 GB 的工具链不是一回事，混在一族会掩盖真正的大头。
FAMILIES = (
    ("esp-", "esp"),
    ("cargo-esp", "cargo"),
    ("v0-rust", "rust"),
    ("apt", "apt"),
    ("linux-", "kernel"),
    ("br-dl-", "br-dl"),
    ("docker.io", "docker"),
)


def _family(key):
    """缓存键 → 族；未识别的一律 `其他`，不硬塞。"""
    for prefix, name in FAMILIES:
        if key.startswith(prefix):
            return name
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
    oldest = _oldest(caches) or {}
    days = _age_days(oldest.get("last_accessed_at"), now)
    evict = "" if days is None else "；最旧键 %d 天未访问，预计 %d 天后释放 %.2f GB" % (
        days,
        max(0, EVICT_DAYS - days),
        oldest.get("size_in_bytes", 0) / 1e9,
    )
    biggest = max(caches, key=lambda c: c.get("size_in_bytes", 0), default={})
    count = doc.get("total_count", len(caches))
    return {
        "n": len(caches),
        "count": count,
        "truncated": count > len(caches),
        "total": total,
        "budget": budget_gb,
        "pct": 100.0 * total / budget_gb if budget_gb else 0.0,
        "headroom": budget_gb - total,
        "families": _families(caches),
        "oldest_key": str(oldest.get("key", ""))[:KEY_SHOW],
        "oldest_days": days,
        "evict_note": evict,
        "big_key": str(biggest.get("key", ""))[:KEY_SHOW],
        "big_family": _family(str(biggest.get("key", ""))),
        "big_gb": biggest.get("size_in_bytes", 0) / 1e9,
    }


def render(s):
    """判读结果 → 巡检行（一到两行；告警行按风险形态二选一，不叠两遍）。"""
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
            "先清陈旧大键%s（本行只诊断，不改退出码）" % (s["pct"], WARN_PCT, s["evict_note"])
        )
    elif s["truncated"]:
        # 响应只取到前 N 条（API 分页上限）：总量与余量都是下界，越线判据可能
        # 漏报——宁可多说一句，也不让"预算看着还行"掩盖更大部分（批792）。
        out.append(
            "CACHE  仅统计前 %d 条（共 %d 条）——总量/余量为下界，越线判据可能漏报；"
            "先按 cache-prune 清单清陈旧键再复核（只诊断，不改退出码）" % (s["n"], s["count"])
        )
    elif s["big_gb"] > 0 and 0 <= s["headroom"] < s["big_gb"]:
        # 未越 90% 但余量小于现存最大单键：换代键写入会瞬时越预算，LRU 按最近访问
        # 驱逐，可能把仍在用的族（通常就是 max 那族）挤掉——两种风险同源，但触发
        # 条件不同，越线行已说过的这里不重复（elif 去重）。
        out.append(
            "CACHE  余量 %.2f GB < 最大单键 %.2f GB（%s：%s）——换代写新键会瞬时越 %.0f GB，"
            "LRU 按最近访问驱逐可能误伤在用族；换代选低频窗口，下一拍核对 CACHE 行（只诊断，不改退出码）"
            % (s["headroom"], s["big_gb"], s["big_family"], s["big_key"], s["budget"])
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
    check("告警带驱逐预计", "3 天后释放 5.00 GB" in warn[1])
    check("越线不叠余量行", all("余量" not in line for line in warn))
    # 换代写窗口（批783）：总量未越 90%，但余量 1.74 GB 小于最大单键 2.96 GB。
    near = {
        "actions_caches": [
            {"key": "esp-ubuntu24-esp32s3-v0.17.1", "size_in_bytes": 2_960_000_000,
             "last_accessed_at": "2026-12-05T00:00:00Z"},
            {"key": "esp-ubuntu24-esp32-v0.17.1", "size_in_bytes": 2_950_000_000,
             "last_accessed_at": "2026-12-03T00:00:00Z"},
            {"key": "br-dl-2024.02.11-abc", "size_in_bytes": 1_050_000_000,
             "last_accessed_at": "2026-12-04T00:00:00Z"},
            {"key": "v0-rust-gate-Linux-x64", "size_in_bytes": 790_000_000,
             "last_accessed_at": "2026-12-02T00:00:00Z"},
            {"key": "apt-v1-Linux-apt-riscv", "size_in_bytes": 310_000_000,
             "last_accessed_at": "2026-12-04T00:00:00Z"},
            {"key": "linux-6.6-source-v1", "size_in_bytes": 140_000_000,
             "last_accessed_at": "2026-12-06T00:00:00Z"},
            {"key": "docker.io-library-buildx", "size_in_bytes": 30_000_000,
             "last_accessed_at": "2026-12-05T00:00:00Z"},
            {"key": "cargo-esp-Linux-x", "size_in_bytes": 30_000_000,
             "last_accessed_at": "2026-12-05T00:00:00Z"},
        ]
    }
    n = summarize(near, now=now)
    near_out = render(n)
    check("余量小于换代键告警", len(near_out) == 2
          and "余量 1.74 GB < 最大单键 2.96 GB（esp：esp-ubuntu24-esp32s3" in near_out[1])
    check("换代告警点名 LRU 误伤", "LRU" in near_out[1] and "esp-ubuntu24-esp32s3" in near_out[1])
    # 分页截断（批792）：只取到前 100 条时总量/余量都是下界，不能因"看着没越线"
    # 就沉默——越线判据可能恰好被截掉的那部分打穿。
    trunc = {
        "total_count": 150,
        "actions_caches": [
            {"key": "esp-ubuntu24-esp32-%03d" % i, "size_in_bytes": 10_000_000,
             "last_accessed_at": "2026-12-05T00:00:00Z"} for i in range(100)
        ],
    }
    t = summarize(trunc, now=now)
    tout = render(t)
    check("截断按总量下界告警", t["truncated"] and len(tout) == 2
          and "仅统计前 100 条（共 150 条）" in tout[1] and "下界" in tout[1])
    mixed = {
        "actions_caches": [
            {"key": "cargo-esp-Linux-x", "size_in_bytes": 30_000_000,
             "last_accessed_at": "2026-12-05T00:00:00Z"},
            {"key": "linux-6.6-source-v1", "size_in_bytes": 140_000_000,
             "last_accessed_at": "2026-12-06T00:00:00Z"},
            {"key": "br-dl-2024.02.11-abc", "size_in_bytes": 1_050_000_000,
             "last_accessed_at": "2026-12-06T00:00:00Z"},
            {"key": "esp-ubuntu24-esp32-v0", "size_in_bytes": 2_700_000_000,
             "last_accessed_at": "2026-12-02T00:00:00Z"},
        ]
    }
    m = summarize(mixed, now=now)
    fam = dict(m["families"])
    check("cargo 不混入 esp 族", abs(fam["esp"] - 2.7) < 1e-6 and abs(fam["cargo"] - 0.03) < 1e-6)
    check("kernel 成族", abs(fam.get("kernel", 0) - 0.14) < 1e-6)
    check("br-dl 成族", abs(fam.get("br-dl", 0) - 1.05) < 1e-6)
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
