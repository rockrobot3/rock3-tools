#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""CI 巡检判据的 CLI 面（批594 自 ci_verdict.py 按职责拆出）：子命令分发与取数适配。

判据核：runs 面住 ci_runs.py、作业面住 ci_jobs.py、卡点面住 ci_busy.py；
本文件只留参数路由、响应装载与打印，口径不在此重复。
"""

import json
import sys

from ci_jobs import (
    CHIP_LEGS,
    RED,
    ann_hint,
    chip_legs,
    classify_jobs,
    red_job_ids,
    red_jobs,
)
from ci_runs import (
    load_runs,
    verdict,
    merge,
    filter_branch,
    red_runs,
    latest_head,
    latest_status,
    latest_id,
    slow_job,
)


def _usage():
    """用法（未知/缺参时打印，退出码 2 与判据的"未定"一致）。"""
    print(
        "用法: ci_verdict.py <runs.json> <本地头 sha|空> [audit] | --merge <runs.json>... "
        "| --red-runs <runs.json> | --red-jobs <jobs.json> | --red-job-ids <jobs.json> "
        "| --ann-hint <annotations.json> | --classify <jobs.json> "
        "| --chip-legs <jobs.json> | --slow-job <jobs.json> | --latest-id <workflow> <runs.json> "
        "| --latest-head <workflow> <runs.json> | --latest-status <workflow> <runs.json> "
        "| --filter-branch <runs.json> <branch>",
        file=sys.stderr,
    )
    return 2


def _runs(path):
    """runs 类响应：解析失败统一报"响应不可解析"并交回 None（调用方按未定返回 2）。"""
    try:
        return load_runs(path)
    except Exception as e:
        print(f"ci-status: 响应不可解析（{e}）", file=sys.stderr)
        return None


def _jobs(path, fn):
    """作业类响应：读 JSON 并套 fn（点名/分类/腿覆盖/耗时），任一步失败交回 None。

    为什么把计算也包进 try：形状坏的响应可能通过 JSON 解析却在遍历时抛（jobs 不是
    列表等），原 main 的九个分支各自包一份，行为在此收成一处。
    """
    try:
        with open(path, encoding="utf-8") as f:
            return fn(json.load(f))
    except Exception as e:
        print(f"ci-status: 作业响应不可解析（{e}）", file=sys.stderr)
        return None


def _cmd_merge(paths):
    """合并多份 runs 响应为一份（保持每 workflow 的最新一条可见）。"""
    try:
        runs = merge(paths)
    except Exception as e:
        print(f"ci-status: 响应不可解析（{e}）", file=sys.stderr)
        return 2
    print(json.dumps({"workflow_runs": runs}, ensure_ascii=False))
    return 0


def _cmd_red_runs(path):
    """红 run 清单：每行 run_id / workflow / head7（作业级点名的输入）。"""
    runs = _runs(path)
    if runs is None:
        return 2
    for rid, name, head in red_runs(runs):
        print(f"{rid}\t{name}\t{head}")
    return 0


def _cmd_red_jobs(path):
    """红/取消作业点名：字段分隔用 \\x1f（非空白）——cancelled 作业的步骤列为空，
    制表符属 IFS 空白会被 shell 的 read 折叠，空列吞掉第三列（批466 实测）。"""
    jobs = _jobs(path, red_jobs)
    if jobs is None:
        return 2
    for name, steps, conc in jobs:
        print(f"{name}\x1f{','.join(steps)}\x1f{conc}")
    return 0


def _cmd_red_job_ids(path):
    """真红作业的（名, id）清单：注解根因取数的输入（cancelled 不在内）。"""
    ids = _jobs(path, red_job_ids)
    if ids is None:
        return 2
    for name, jid in ids:
        print(f"{name}\t{jid}")
    return 0


def _cmd_ann_hint(path):
    """首条 failure 注解的单行摘要（无 failure 输出空行，退出码仍 0）。"""
    try:
        with open(path, encoding="utf-8") as f:
            hint = ann_hint(json.load(f))
    except Exception as e:
        print(f"ci-status: 注解响应不可解析（{e}）", file=sys.stderr)
        return 2
    if hint:
        print(hint)
    return 0


def _cmd_classify(path):
    """红 run 的作业分类：0=有真失败、2=仅取消、1=无可判作业（退出码即分类）。"""
    code = _jobs(path, classify_jobs)
    if code is None:
        return 2
    print({0: "有真失败作业", 2: "仅取消作业（覆盖未发生）", 1: "无可判作业"}[code])
    return code


def _cmd_chip_legs(path):
    """五芯片具名腿覆盖：齐则 0，缺则 2 并逐条点名。"""
    got = _jobs(path, chip_legs)
    if got is None:
        return 2
    seen, missing = got
    print(f"五芯片具名腿 {len(seen)}/{len(CHIP_LEGS)}")
    for leg, why in missing:
        print(f"{why}  {leg}")
    return 0 if not missing else 2


def _cmd_slow_job(path):
    """最慢腿耗时行（含未收口尾注，批486/526/534）。"""
    got = _jobs(path, slow_job)
    if got is None:
        return 2
    name, minutes, pending, queued = got
    if name:
        print(f"{name}  {minutes:.1f} min{_pending_tail(pending, queued)}")
    return 0


def _pending_tail(pending, queued):
    """慢腿行的未收口尾注：还差谁、是否含排队——两种卡法（编译慢/容量）不同形。"""
    if not pending:
        return ""
    listed = "、".join(pending[:3])
    more = " 等" if len(pending) > 3 else ""
    wait = f"；其中 {queued} 个仍在排队（runner 未分配）" if queued else ""
    return (
        f"（run 未收口：另有 {len(pending)} 个作业未完成：{listed}{more}{wait}；"
        "此值为已完成作业的最大值）"
    )


def _cmd_latest(fn, name, path):
    """--latest-{head,status,id} 共用：按名取最新一条的某个字段。"""
    runs = _runs(path)
    if runs is None:
        return 2
    print(fn(name, runs))
    return 0


def _cmd_filter_branch(path, branch):
    """全局 runs 按分支过滤（批608）：分支索引滞后时的客户端兜底，输出 runs 形状。"""
    runs = _runs(path)
    if runs is None:
        return 2
    print(json.dumps({"workflow_runs": filter_branch(runs, branch)}, ensure_ascii=False))
    return 0


def _cmd_verdict(path, local, audit=False):
    """默认面：各 workflow 最新一条的结论行 + 退出码（0 绿 / 1 红 / 2 未定）。

    `audit`（批663）：`--head` 取证模式——文案称"取证头"，不称"本地头"。
    """
    runs = _runs(path)
    if runs is None:
        return 2
    lines, code = verdict(runs, local, audit=audit)
    print("\n".join(lines))
    return code


_LATEST_FNS = {
    "--latest-head": latest_head,
    "--latest-status": latest_status,
    "--latest-id": latest_id,
}

_ONE_ARG = {
    "--red-runs": _cmd_red_runs,
    "--red-jobs": _cmd_red_jobs,
    "--red-job-ids": _cmd_red_job_ids,
    "--ann-hint": _cmd_ann_hint,
    "--classify": _cmd_classify,
    "--chip-legs": _cmd_chip_legs,
    "--slow-job": _cmd_slow_job,
}


def main():
    """只做路由（批550：原 112 行九分支拆为每子命令一个短处理器）。"""
    cmd, args = (sys.argv[1], sys.argv[2:]) if len(sys.argv) > 1 else ("", [])
    if cmd == "--merge" and args:
        return _cmd_merge(args)
    if cmd == "--filter-branch" and len(args) == 2:
        return _cmd_filter_branch(args[0], args[1])
    if cmd in _ONE_ARG and len(args) == 1:
        return _ONE_ARG[cmd](args[0])
    if cmd in _LATEST_FNS and len(args) == 2:
        return _cmd_latest(_LATEST_FNS[cmd], args[0], args[1])
    if cmd and not cmd.startswith("--") and len(args) in (1, 2):
        return _cmd_verdict(cmd, args[0], audit=(len(args) == 2 and args[1] == "audit"))
    return _usage()


if __name__ == "__main__":
    sys.exit(main())
