#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""周程判据（2026-11-30 批421，机制单点，与 ci_verdict.py 分工）。

为什么单独成判据：`schedule:` 触发的流水线**不跑不会有任何门变红**——runs 列表
里没有它，漂红巡检按"本分支无新 run"放过；而 GitHub 在仓库长期无活动后会停用
schedule，失活是静默的。release-anon 的周程首跑（批344）就是当前实例：cron 已
在册，03:00 UTC 后数小时 runs 仍为 0，巡检却全绿。

判据两分（批570 补结论面）：
  ① 活性：每个带 schedule 的 workflow 取"最新一条 run 的 created_at"为锚；从未
     跑过则以工作流入册日（git 首加提交的提交时刻）为锚——宽限期给足，防"刚入册
     还没到第一个周期"误报。锚龄 > days 即失活。
  ② 结论：每周程以最新 run 的 conclusion 判绿/红。只看活性时，一条真红的周程
     run 在连续推送把它挤出 runs 窗口（20 条）后再无人判——coverage 与
     release-anon 不在每拍补取清单里，此前它们的结论根本没有任何判据消费。
     未收口（in_progress/queued）与 cancelled 都不是结论，按未定计，不冒充绿。

输入（JSON 文件，由 ci-status.sh 拼装）：
    {"days": 14, "now": "2026-11-30T08:40:00Z",
     "items": [{"name": "release-anon", "runs": "/tmp/x.json",
                "added": "2026-11-29T10:00:00+08:00", "verdict": true}]}

`verdict`（批570）：该项最新 run 是否还判结论。每拍门禁腿（GATE_WORKFLOWS）的最新
run 已由漂红判据逐拍判定，周程面只判活性，主脚本置 false——否则推送触发的在跑 run
会被渲染成"周程未收口"；缺省按 true（fail-closed，未标注的周程照判）。

退出码：0 = 全部在宽限内且最新 run 已收口为 success（或尚无 run 但入册在宽限内）；
        1 = 有周程失活；2 = 取数/解析失败，或最新 run 未收口/被取消（未定）；
        3 = 最新 run 真红（由 ci-status 合流为漂红 rc=1）。
"""

import json
import sys
from datetime import datetime, timezone

from ci_runs import run_order

# 与 ci_verdict.RED 同口径：这四个结论是"确证红"，不是未定。
RED = {"failure", "timed_out", "action_required", "stale"}


def parse_iso(text):
    """ISO8601 → aware datetime；支持 Z 后缀与 +08:00 偏移。"""
    if text.endswith("Z"):
        text = text[:-1] + "+00:00"
    return datetime.fromisoformat(text)


def latest_run(path):
    """读一份 workflow runs 响应，返回最新一条 run（无 run 则 None）。

    新旧序与漂红判据共用 [`run_order`]：`created_at` 只到秒，同秒并列（周程与
    手动触发撞车）必须按 run id 决胜，否则可能取到旧 run 的结论（批627）。
    """
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if "workflow_runs" not in doc:
        raise ValueError(doc.get("message", "缺 workflow_runs"))
    runs = doc["workflow_runs"]
    if not runs:
        return None
    return max(runs, key=run_order)


def run_state(run):
    """最新周程 run → (态, 说明)；态 ∈ {"ok", "red", "undet", "none"}。

    取消不算结论（与 ci_verdict 同口径）：覆盖未发生，按未定计。
    """
    if run is None:
        return "none", "尚无 run"
    conc = run.get("conclusion")
    head = (run.get("head_sha") or "")[:7]
    if conc == "success":
        return "ok", "结论 success"
    if conc in RED:
        return "red", f"结论 {conc}（head {head}）"
    if conc == "cancelled":
        return "undet", "结论 cancelled（取消不是结论）"
    status = run.get("status") or "?"
    if status != "completed":
        return "undet", f"未收口（status={status}）"
    return "undet", f"结论 {conc}（非绿，不冒充绿）"


def age_days(anchor, now):
    delta = now - parse_iso(anchor)
    return delta.days


def _item_line(name, run, added, now, days, judge_conc):
    """单件判定（批751 自 judge 拆出）→ (结论行, 该件退出码候选)。

    结论态优先于年龄行（批570）：真红/未定自带年龄成行，只有判绿的件进 OK 行；
    失活与红同时成立时红优先（红更具体）。判定与文案同源一次算，judge 只汇总。
    """
    latest = (run or {}).get("created_at") or ""
    anchor = latest or added
    if not anchor:
        raise ValueError(f"{name}: 既无 run 也无入册日")
    age = age_days(anchor, now)
    basis = "最近 run" if latest else "工作流入册"
    age_txt = f"{basis} {age} 天前"
    state, note = run_state(run)
    if judge_conc and state == "red":
        return (
            f"FAIL  周程 {name}：最新 run 真红（{note}；{age_txt}，宽限 {days} 天）",
            3,
        )
    if judge_conc and state == "undet":
        return (
            f"NOTE  周程 {name}：最新 run {note}——未定，不冒充绿"
            f"（{age_txt}，宽限 {days} 天）",
            2,
        )
    if age > days:
        return (f"FAIL  周程 {name} 失活：{age_txt}（宽限 {days} 天）", 1)
    tail = f"，{note}" if judge_conc else ""
    return (f"OK    周程 {name}：{age_txt}（宽限 {days} 天{tail}）", 0)


def judge(items, now, days):
    """逐件判龄与结论；返回 (结论行列表, 退出码)。取数/形状问题抛 ValueError。"""
    lines, code = [], 0
    for it in items:
        name = it.get("name") or "?"
        line, one = _item_line(
            name,
            latest_run(it["runs"]),
            it.get("added") or "",
            now,
            days,
            it.get("verdict", True),
        )
        lines.append(line)
        code = max(code, one)
    return lines, code


def self_test():
    """十一例：绿/宽限边界/失活/失败未跑/无锚点/真红/未收口/取消/红优先/门禁腿只判活性。"""
    import tempfile

    now = parse_iso("2026-11-30T08:00:00Z")

    def fixture(days_ago, count=1, conclusion="success", status="completed"):
        stamp = now.fromtimestamp(now.timestamp() - days_ago * 86400, tz=timezone.utc)
        iso = stamp.isoformat().replace("+00:00", "Z")
        run = {"created_at": iso, "conclusion": conclusion, "status": status,
               "head_sha": "0" * 40}
        doc = {"workflow_runs": [run] * count} if count else {"workflow_runs": []}
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8")
        json.dump(doc, f)
        f.close()
        return f.name, iso

    cases = []
    f, _ = fixture(2)
    cases.append(("新 run 在宽限内", [{"name": "a", "runs": f}], 0))
    f, _ = fixture(14)
    cases.append(("恰在宽限边界放行", [{"name": "a", "runs": f}], 0))
    f, _ = fixture(15)
    cases.append(("超宽限即失活", [{"name": "a", "runs": f}], 1))
    f, iso = fixture(0, count=0)
    cases.append(("无 run 但新入册放行", [{"name": "a", "runs": f, "added": iso}], 0))
    cases.append(("无 run 且入册过期即失活", [{"name": "a", "runs": f,
                                              "added": "2026-11-01T00:00:00Z"}], 1))
    f, _ = fixture(0, count=0)
    cases.append(("无锚点即 fail-closed", [{"name": "a", "runs": f}], "raise"))
    f, _ = fixture(1, conclusion="failure")
    cases.append(("最新 run 真红", [{"name": "a", "runs": f}], 3))
    f, _ = fixture(1, conclusion=None, status="in_progress")
    cases.append(("最新 run 未收口按未定", [{"name": "a", "runs": f}], 2))
    f, _ = fixture(1, conclusion="cancelled")
    cases.append(("最新 run 取消按未定", [{"name": "a", "runs": f}], 2))
    f, _ = fixture(15, conclusion="failure")
    cases.append(("失活且红时红优先", [{"name": "a", "runs": f}], 3))
    f, _ = fixture(1, conclusion="failure")
    cases.append(("每拍门禁腿只判活性", [{"name": "a", "runs": f, "verdict": False}], 0))
    # 同秒并列（批627）：created_at 只到秒，按 run id 取新——先绿后红同秒时
    # 必须判红（旧实现只按秒级时间取，可能取到绿色的旧 run）。
    _, iso = fixture(1)
    f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8")
    json.dump({"workflow_runs": [
        {"id": 10, "created_at": iso, "status": "completed",
         "conclusion": "success", "head_sha": "0" * 40},
        {"id": 11, "created_at": iso, "status": "completed",
         "conclusion": "failure", "head_sha": "0" * 40},
    ]}, f)
    f.close()
    cases.append(("同秒先绿后红按id判红", [{"name": "a", "runs": f.name}], 3))

    ok = True
    for name, items, expect in cases:
        try:
            _lines, got = judge(items, now, 14)
        except ValueError:
            got = "raise"
        passed = got == expect
        ok = ok and passed
        print(("PASS  " if passed else "FAIL  ") + "周程判据自检：" + name)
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
        lines, code = judge(spec["items"], now, int(spec["days"]))
    except (OSError, KeyError, ValueError) as e:
        print(f"FAIL  周程判据取数失败（fail-closed）: {e}", file=sys.stderr)
        return 2
    for line in lines:
        print(line)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv))
