#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""发布面判据（批571，机制单点）：publish 最近一条 run 的结论。

为什么需要：publish 由 `v*` 标签 / main / 手动触发，分支窗口（dev/hubs-01 最近
20 条）里永远看不到它；漂红巡检查不到"标签构建红"。正式发布制品因此可能静默
停在旧标签，而 release-anon 周程验证的是"已发布制品可匿名回读"——旧标签仍可读，
它不负责"这一次标签构建有没有成功"。两者分工：本判据管构建结论，release-anon
管制品可读性。

判据：取最近一条 publish run（不限分支、按 created_at），判 conclusion：
  success                          → 0（绿）
  failure/timed_out/action_required/stale → 3（真红，由巡检合流为漂红 rc=1）
  cancelled / 未收口                → 2（取消不是结论、未定）
  无 run / 响应形状坏               → 2（fail-closed：发布面从未运行同样不冒充绿）
"""

import json
import sys
from datetime import datetime, timezone

# 与 ci_verdict.RED / ci_sched.RED 同口径。
RED = {"failure", "timed_out", "action_required", "stale"}


def parse_iso(text):
    """ISO8601（`%Y-%m-%dT%H:%M:%SZ`）→ aware datetime；坏格式抛 ValueError。"""
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    return datetime.fromisoformat(text)


def load_runs(path):
    """读 runs 响应；缺 workflow_runs 即抛（限流错误体不得当成空集）。"""
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if "workflow_runs" not in doc:
        raise ValueError(doc.get("message", "缺 workflow_runs"))
    return doc["workflow_runs"]


def latest(runs):
    """最近一条 run（按 created_at；无 run 返回 None）。"""
    if not runs:
        return None
    return max(runs, key=lambda r: r.get("created_at") or "")


def target(run):
    """run 的触发目标：`<event> @ <head_branch>`（标签推送时 head_branch 即标签名）。"""
    return f"{run.get('event') or '?'} @ {run.get('head_branch') or '?'}"


def describe(run, now):
    """最近一条 publish run → (退出码, 结论行)。"""
    if run is None:
        return 2, "NOTE  发布面 publish 尚无 run（fail-closed：发布面未运行，未定）"
    head = (run.get("head_sha") or "")[:7]
    stamp = run.get("created_at") or ""
    age = f"{age_days(stamp, now)} 天前" if stamp else "创建时刻缺失"
    conc = run.get("conclusion")
    if conc in RED:
        return 3, (
            f"FAIL  发布面 publish 最近 run（{target(run)}）：真红"
            f"（结论 {conc}，head {head}，{age}）"
        )
    if conc == "success":
        return 0, (
            f"REL  发布面 publish 最近 run（{target(run)}）：结论 success"
            f"（head {head}，{age}）"
        )
    if conc == "cancelled":
        return 2, (
            f"NOTE  发布面 publish 最近 run（{target(run)}）：结论 cancelled"
            f"（取消不是结论，head {head}，{age}）"
        )
    status = run.get("status") or "?"
    return 2, (
        f"NOTE  发布面 publish 最近 run（{target(run)}）：未收口"
        f"（status={status}，head {head}，{age}）"
    )


def age_days(stamp, now):
    """创建时刻到现在的整日数；坏格式抛 ValueError。"""
    return (now - parse_iso(stamp)).days


def judge(path, now=None):
    """读响应并给出 (退出码, 行列表)；形状坏抛 ValueError。now 仅供自检钉时刻。"""
    runs = load_runs(path)
    if now is None:
        now = datetime.now(timezone.utc)
    code, line = describe(latest(runs), now)
    return code, [line]


def self_test():
    """六例：绿/真红/取消/未收口/无 run/形状坏。"""
    import tempfile

    def fixture(doc):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False,
                                        encoding="utf-8")
        json.dump(doc, f)
        f.close()
        return f.name

    base = {
        "event": "push",
        "head_branch": "v0.0.8",
        "head_sha": "a76eac4bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "created_at": "2026-12-01T00:00:00Z",
        "status": "completed",
    }

    def run(**over):
        out = dict(base)
        out.update(over)
        return out

    cases = [
        ("结论 success 判绿", {"workflow_runs": [run(conclusion="success")]}, 0),
        ("结论 failure 判真红", {"workflow_runs": [run(conclusion="failure")]}, 3),
        ("结论 cancelled 按未定", {"workflow_runs": [run(conclusion="cancelled")]}, 2),
        ("未收口按未定",
         {"workflow_runs": [run(conclusion=None, status="in_progress")]}, 2),
        ("无 run 按未定", {"workflow_runs": []}, 2),
        ("缺 workflow_runs 即拒", {"message": "API rate limit exceeded"}, "raise"),
    ]
    ok = True
    now = parse_iso("2026-12-02T00:00:00Z")
    for name, doc, expect in cases:
        path = fixture(doc)
        try:
            got, _lines = judge(path, now)
        except ValueError:
            got = "raise"
        passed = got == expect
        ok = ok and passed
        print(("PASS  " if passed else "FAIL  ") + "发布面判据自检：" + name)
    return 0 if ok else 1


def main(argv):
    if "--self-test" in argv[1:]:
        return self_test()
    if len(argv) != 2:
        print("用法: ci_release.py <runs.json> | --self-test", file=sys.stderr)
        return 2
    try:
        code, lines = judge(argv[1])
    except (OSError, ValueError) as e:
        print(f"FAIL  发布面判据取数失败（fail-closed）: {e}", file=sys.stderr)
        return 2
    for line in lines:
        print(line)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv))
