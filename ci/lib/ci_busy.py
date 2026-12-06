#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""卡点判据（批572，机制单点）：未收口腿"卡在哪"。

为什么独立成模块：ci_verdict.py 已到 480+ 行，逼近 500 硬线；卡点面只被巡检的
STUCK 渲染消费，与"结结论据"职责不同。runs 面的 latest_by_name/run_age 从
ci_verdict 同目录 import，不抄第二份。

两个子命令：
  --stuck <分钟> <runs.json>  未收口且已运行 >= 分钟的 workflow，每行
                              name/id/head7/age，最久优先（阈值是策略，由
                              ci-status.sh 的 STUCK_MIN 传入）。
  --busy-job <jobs.json>      五元组 job/step/step_age/pending/queued：选已运行最久
                              的 in_progress 作业与其进行中步骤；全部排队时 job 为
                              空串（容量问题）；无未完成作业不输出（0 退出）；
                              响应坏退 2。
"""

import json
import sys
from datetime import datetime, timezone

from ci_runs import latest_by_name, run_age


def stuck_runs(runs, min_age, now=None):
    """未收口且已运行 >= min_age 分钟的 workflow → (name, id, head7, age)，最久优先。"""
    out = []
    for name, run in latest_by_name(runs).items():
        if (run.get("status") or "?") == "completed":
            continue
        age = run_age(run, now)
        if age >= int(min_age):
            out.append((name, str(run.get("id") or ""),
                        (run.get("head_sha") or "")[:7], age))
    return sorted(out, key=lambda row: -row[3])


def _step_age(start, now):
    """步骤/作业开始时刻到现在的整分钟数；缺失或坏格式返回 -1。"""
    if not start:
        return -1
    try:
        begin = datetime.strptime(start, "%Y-%m-%dT%H:%M:%SZ")
    except ValueError:
        return -1
    return int((now - begin.replace(tzinfo=timezone.utc)).total_seconds() // 60)


def _live_step(job):
    """作业里 `status=in_progress` 的步骤 → (步骤名, 起点)；无则 ("", 作业起点)。

    步骤起点缺失时退回作业起点（批572 口径）：卡点诊断宁可少几分钟精度，也不能
    因为字段缺席就报 -1（那会把"在跑"误读成"不知道"）。
    """
    start = job.get("started_at") or ""
    for s in job.get("steps", []):
        if s.get("status") == "in_progress":
            return s.get("name") or "", s.get("started_at") or start
    return "", start


def _groups(jobs):
    """作业三分组单点（批750）：(未完成, 其中排队数, 其中在跑)。

    "未完成 ≠ 在跑"是卡点判据的核心区分（runner 容量 vs 编译慢）；三份派生
    同源一次算，别让调用方各写一遍过滤条件。
    """
    pending = [j for j in jobs if (j.get("status") or "?") != "completed"]
    queued = sum(1 for j in pending if j.get("status") == "queued")
    running = [j for j in pending if j.get("status") == "in_progress"]
    return pending, queued, running


def busy_job(doc, now=None):
    """作业响应 → (job, step, step_age, pending, queued)；无未完成作业返回 None。

    选已运行最久的 in_progress 作业（墙钟的决定者）；step 取其 steps 里
    status=in_progress 的那条，步骤 started_at 缺失时退回作业 started_at。
    全部在排队时 job 为空串——runner 容量，不是编译慢。
    """
    if now is None:
        now = datetime.now(timezone.utc)
    pending, queued, running = _groups(doc.get("jobs", []))
    if not pending:
        return None
    if not running:
        return ("", "", -1, len(pending), queued)
    job = min(running, key=lambda j: j.get("started_at") or "9999")
    step, start = _live_step(job)
    return (job.get("name") or "?", step, _step_age(start, now),
            len(pending), queued)


def load_runs(path):
    """runs 响应必须含 workflow_runs 列表（限流错误体不得当成空集）。"""
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if "workflow_runs" not in doc:
        raise ValueError(doc.get("message", "缺 workflow_runs"))
    return doc["workflow_runs"]


def cmd_stuck(argv):
    """--stuck：阈值、runs 文件；形状坏退 2。"""
    if len(argv) != 2:
        return usage()
    try:
        rows = stuck_runs(load_runs(argv[1]), argv[0])
    except (OSError, ValueError) as e:
        print(f"ci-status: 卡点判据取数失败（{e}）", file=sys.stderr)
        return 2
    for name, rid, head, age in rows:
        print(f"{name}\t{rid}\t{head}\t{age}")
    return 0


def cmd_busy(argv):
    """--busy-job：作业响应；无未完成作业不输出。"""
    if len(argv) != 1:
        return usage()
    try:
        with open(argv[0], encoding="utf-8") as f:
            got = busy_job(json.load(f))
    except (OSError, ValueError) as e:
        print(f"ci-status: 作业响应不可解析（{e}）", file=sys.stderr)
        return 2
    if got is None:
        return 0
    job, step, age, pending, queued = got
    print(f"{job}\x1f{step}\x1f{age}\x1f{pending}\x1f{queued}")
    return 0


def usage():
    print("用法: ci_busy.py --stuck <分钟> <runs.json> | --busy-job <jobs.json> "
          "| --self-test", file=sys.stderr)
    return 2


def self_test():
    """六例：stuck 阈值/排序、busy 在跑/排队/已收口。时刻固定，不触网。"""
    import tempfile

    now = datetime(2026, 12, 2, 8, 0, 0, tzinfo=timezone.utc)

    def stamp(minutes_ago):
        return (now.timestamp() - minutes_ago * 60)

    def iso(minutes_ago):
        return datetime.fromtimestamp(stamp(minutes_ago), tz=timezone.utc) \
            .strftime("%Y-%m-%dT%H:%M:%SZ")

    def fixture(doc):
        f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False,
                                        encoding="utf-8")
        json.dump(doc, f)
        f.close()
        return f.name

    runs = [
        {"name": "gate", "status": "in_progress", "created_at": iso(30),
         "id": 1, "head_sha": "a" * 40},
        {"name": "platforms", "status": "in_progress", "created_at": iso(40),
         "id": 2, "head_sha": "b" * 40},
        {"name": "hosts", "status": "completed", "conclusion": "success",
         "created_at": iso(50), "id": 3, "head_sha": "c" * 40},
    ]
    cases = [
        ("卡点最久优先", stuck_runs(runs, 20, now),
         [("platforms", "2", "bbbbbbb", 40), ("gate", "1", "aaaaaaa", 30)]),
        ("阈值以下不点名", stuck_runs(runs, 45, now), []),
    ]
    jobs_doc = {"jobs": [
        {"name": "old", "status": "in_progress",
         "started_at": iso(35), "steps": [
             {"name": "checkout", "status": "completed"},
             {"name": "cargo test", "status": "in_progress",
              "started_at": iso(12)}]},
        {"name": "new", "status": "in_progress",
         "started_at": iso(5), "steps": []},
        {"name": "wait", "status": "queued"},
    ]}
    cases.append(("在跑作业取最久并点名步骤", busy_job(jobs_doc, now),
                  ("old", "cargo test", 12, 3, 1)))
    cases.append(("全部排队时 job 为空", busy_job(
        {"jobs": [{"name": "a", "status": "queued"},
                  {"name": "b", "status": "queued"}]}, now),
        ("", "", -1, 2, 2)))
    cases.append(("无未完成作业不渲染", busy_job(
        {"jobs": [{"name": "a", "status": "completed"}]}, now), None))
    bad = fixture({"message": "API rate limit exceeded"})
    try:
        load_runs(bad)
        got = "no-raise"
    except ValueError:
        got = "raise"
    cases.append(("错误体即拒", got, "raise"))

    ok = True
    for name, got, expect in cases:
        passed = got == expect
        ok = ok and passed
        print(("PASS  " if passed else "FAIL  ") + "卡点判据自检：" + name)
    return 0 if ok else 1


def main(argv):
    if len(argv) < 2:
        return usage()
    if argv[1] == "--self-test":
        return self_test()
    if argv[1] == "--stuck":
        return cmd_stuck(argv[2:])
    if argv[1] == "--busy-job":
        return cmd_busy(argv[2:])
    return usage()


if __name__ == "__main__":
    sys.exit(main(sys.argv))
