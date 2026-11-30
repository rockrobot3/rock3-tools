#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""周程活性判据（2026-11-30 批421，机制单点，与 ci_verdict.py 分工）。

为什么单独成判据：`schedule:` 触发的流水线**不跑不会有任何门变红**——runs 列表
里没有它，漂红巡检按"本分支无新 run"放过；而 GitHub 在仓库长期无活动后会停用
schedule，失活是静默的。release-anon 的周程首跑（批344）就是当前实例：cron 已
在册，03:00 UTC 后数小时 runs 仍为 0，巡检却全绿。

判据：每个带 schedule 的 workflow 取"最新一条 run 的 created_at"为锚；从未跑过
则以工作流入册日（git 首加提交的提交时刻）为锚——宽限期给足，防"刚入册还没到
第一个周期"误报。锚龄 > days 即失活。

输入（JSON 文件，由 ci-status.sh 拼装）：
    {"days": 14, "now": "2026-11-30T08:40:00Z",
     "items": [{"name": "release-anon", "runs": "/tmp/x.json",
                "added": "2026-11-29T10:00:00+08:00"}]}

退出码：0 = 全部在宽限内；1 = 有周程失活；2 = 取数/解析失败（fail-closed）。
"""

import json
import sys
from datetime import datetime, timezone


def parse_iso(text):
    """ISO8601 → aware datetime；支持 Z 后缀与 +08:00 偏移。"""
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    return datetime.fromisoformat(text)


def latest_created(path):
    """读一份 workflow runs 响应，返回最新 created_at 字符串（无 run 则 None）。"""
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if "workflow_runs" not in doc:
        raise ValueError(doc.get("message", "缺 workflow_runs"))
    stamps = [r.get("created_at") or "" for r in doc["workflow_runs"]]
    return max(stamps) if stamps else None


def age_days(anchor, now):
    delta = now - parse_iso(anchor)
    return delta.days


def judge(items, now, days):
    """逐件判龄；返回 (结论行列表, 是否失活)。取数/形状问题抛 ValueError。"""
    lines = []
    stale = False
    for it in items:
        name = it.get("name") or "?"
        latest = latest_created(it["runs"])
        added = it.get("added") or ""
        anchor = latest or added
        if not anchor:
            raise ValueError(f"{name}: 既无 run 也无入册日")
        age = age_days(anchor, now)
        basis = "最近 run" if latest else "工作流入册"
        if age > days:
            stale = True
            lines.append(f"FAIL  周程 {name} 失活：{basis} 已 {age} 天（宽限 {days} 天）")
        else:
            lines.append(f"OK    周程 {name}：{basis} {age} 天前（宽限 {days} 天）")
    return lines, stale


def self_test():
    """五例：新 run / 恰在宽限 / 超宽限 / 无 run 但新入册 / 无 run 且过期。"""
    import tempfile

    now = parse_iso("2026-11-30T08:00:00Z")

    def fixture(days_ago, count=1):
        stamp = now.fromtimestamp(now.timestamp() - days_ago * 86400, tz=timezone.utc)
        iso = stamp.isoformat().replace("+00:00", "Z")
        doc = {"workflow_runs": [{"created_at": iso}] * count} if count else {"workflow_runs": []}
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8")
        json.dump(doc, f)
        f.close()
        return f.name, iso

    cases = []
    f, _ = fixture(2)
    cases.append(("新 run 在宽限内", [{"name": "a", "runs": f}], False))
    f, _ = fixture(14)
    cases.append(("恰在宽限边界放行", [{"name": "a", "runs": f}], False))
    f, _ = fixture(15)
    cases.append(("超宽限即失活", [{"name": "a", "runs": f}], True))
    f, iso = fixture(0, count=0)
    cases.append(("无 run 但新入册放行", [{"name": "a", "runs": f, "added": iso}], False))
    cases.append(("无 run 且入册过期即失活", [{"name": "a", "runs": f,
                                              "added": "2026-11-01T00:00:00Z"}], True))
    f, _ = fixture(0, count=0)
    cases.append(("无锚点即 fail-closed", [{"name": "a", "runs": f}], "raise"))

    ok = True
    for name, items, expect in cases:
        try:
            _lines, stale = judge(items, now, 14)
            got = stale
        except ValueError:
            got = "raise"
        passed = got == expect
        ok = ok and passed
        print(("PASS  " if passed else "FAIL  ") + "周程活性自检：" + name)
    return 0 if ok else 1


def main(argv):
    if "--self-test" in argv[1:]:
        return self_test()
    if len(argv) != 2:
        print("用法: ci_sched.py <spec.json> | --self-test", file=sys.stderr)
        return 2
    try:
        with open(argv[1], encoding="utf-8") as f:
            spec = json.load(f)
        now = parse_iso(spec["now"])
        lines, stale = judge(spec["items"], now, int(spec["days"]))
    except (OSError, KeyError, ValueError) as e:
        print(f"FAIL  周程活性判据取数失败（fail-closed）: {e}", file=sys.stderr)
        return 2
    for line in lines:
        print(line)
    return 1 if stale else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
