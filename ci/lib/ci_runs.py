#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""CI 漂红判据核（runs 面，批594 自 ci_verdict.py 按职责下沉）。

输入：Actions runs 列表 JSON + 本地头 sha；输出：逐 workflow 结论行与退出码。
口径（与 rock3-tools/ci/README.md 同文）：
  0 = 各 workflow 最新一条均 success（cancelled 不落在本地头时不算红）
  1 = 任一 workflow 最新一条 failure / timed_out / action_required / stale
  2 = 任一最新一条仍在跑、本地头没有任何 run、或本地头最新一条被取消（未定不冒充绿）

为什么"本地头被取消"必须报未定、为什么"任一仍在跑"不能读成绿、--merge 的取数
根因，见 git 历史 0.0.8 批172/399/424 的提交说明与本模块测试；CLI 子命令分发、
作业面与卡点面分别住 ci_verdict.py / ci_jobs.py / ci_busy.py。
"""

import datetime
import json

from ci_jobs import RED


def load_runs(path):
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if "workflow_runs" not in doc:
        raise ValueError(doc.get("message", "缺 workflow_runs"))
    return doc["workflow_runs"]


def run_order(run):
    """同 workflow 内的新旧序：`created_at` 优先，秒级并列时用 run id 决胜（批626）。

    GitHub 的 `created_at` 只到秒：同一秒内的两次运行（快速连推/推送与手动触发
    撞车）靠列表顺序碰运气——先绿后红同秒时会把红读成绿。run id 单调递增，
    是同秒并列时可靠的决胜键；缺 id 的夹具按 0 处理，不与真实 id 争先后。
    周程判据（ci_sched）同样按本键取最新，避免第二份排序口径。
    """
    rid = run.get("id")
    return (run.get("created_at") or "", rid if isinstance(rid, int) else 0)


def latest_by_name(runs):
    latest = {}
    for run in runs:
        name = run.get("name") or "?"
        cur = latest.get(name)
        if cur is None or run_order(run) > run_order(cur):
            latest[name] = run
    return latest


def mark(run):
    if (run.get("status") or "?") != "completed":
        return "RUNNING"
    conc = run.get("conclusion")
    if conc in RED:
        return "RED"
    if conc == "success":
        return "OK"
    return "CANCELLED"


def pending_note(run):
    """未收口 run 的状态注记（批534）：queued 点名 runner 未分配，其余非 in_progress
    回显原词。为什么单列："还在跑"与"还没人接单"都是未定，但卡法不同——前者看
    SLOW 的最慢腿，后者是 runner 容量，处置入口不同；只打 RUNNING 会让两者同形。
    """
    st = run.get("status") or "?"
    if st in ("completed", "in_progress"):
        return ""
    if st == "queued":
        return " （queued：尚未分配 runner）"
    return f" （status={st}）"


def run_age(run, now=None):
    """run 创建至现在的整分钟数（批572）；created_at 缺失或坏格式返回 -1。

    只给未收口行用：`RUNNING` 只说明"没结论"，读者还要知道"等了多久"——零额外
    请求（created_at 已在 runs 响应里）。坏格式不猜，返回 -1 由调用方省略时长。
    """
    stamp = run.get("created_at") or ""
    if not stamp:
        return -1
    if now is None:
        now = datetime.datetime.now(datetime.timezone.utc)
    try:
        return int((now - _parse_utc(stamp)).total_seconds() // 60)
    except ValueError:
        return -1


def _verdict_row(name, run, local, audit, now):
    """单 workflow 的结论行 + 该行事实（批743 自 verdict 拆出）。

    行文本与四个判定（落在本地头 / 未收口 / 真红 / 本地头被取消）同源一次算：
    原实现的行构造与 `|=` 汇总各算一遍，verdict 的 CC 因此到 27，改一处判据要
    同步两处。返回值 = (行, facts 四元组)，汇总只在 [`verdict`] 一处。
    """
    on_head = bool(local) and (run.get("head_sha") or "") == local
    pending = (run.get("status") or "?") != "completed"
    note = pending_note(run)
    if pending:
        age = run_age(run, now)
        if age >= 0:
            note += f"，已运行 {age}m"
    tag = "  <- 取证头" if (on_head and audit) else ("  <- 本地头" if on_head else "")
    line = (
        f"{mark(run):9} {name:12} conclusion={(run.get('conclusion') or '-'):12}"
        f" head={(run.get('head_sha') or '')[:7]}{tag}{note}"
    )
    facts = (
        on_head,
        pending,
        run.get("conclusion") in RED,
        on_head and mark(run) == "CANCELLED",
    )
    return line, facts


def _no_run_line(lbl, local, audit):
    """本地头没有任何 run 的文案：取证模式（批663）称"无 run"，不冒充"刚推送"。

    取证头是历史头，可能早已推送过；沿用"刚推送"会让读者误判为推送延迟。
    """
    if audit:
        return f"ci-status: {lbl} {local[:7]} 无 run（未推送或全被 paths-ignore 跳过）"
    return f"ci-status: {lbl} {local[:7]} 尚无 run（未推送、刚推送或全被 paths-ignore 跳过）"


def _rollup(rows):
    """行事实汇总（批743）：(落在本地头, 未收口, 真红, 本地头被取消) 四计数。

    只做汇总，不再碰行文本——判据与文案分家后，verdict 只读四元组决定退出码。
    """
    same = pending = red = cancel = 0
    for _, f in rows:
        same += f[0]
        pending |= f[1]
        red |= f[2]
        cancel |= f[3]
    return same, pending, red, cancel


def verdict(runs, local, now=None, audit=False):
    latest = latest_by_name(runs)
    # 取证模式（批663）：--head 审计的是历史头，不是当前分支头——文案与行尾标记
    # 都必须称"取证头"，否则读者会把它误读成"本地头没跑"。
    lbl = "取证头" if audit else "本地头"
    rows = [_verdict_row(n, latest[n], local, audit, now) for n in sorted(latest)]
    lines = [line for line, _ in rows]
    same_head, has_pending, has_red, cancel_on_head = _rollup(rows)
    if local and same_head == 0:
        lines.append(_no_run_line(lbl, local, audit))
    if cancel_on_head:
        lines.append(f"ci-status: {lbl}最新一条被取消——取消不是结论，等后续推送补覆盖")
    code = 1 if has_red else (
        2 if has_pending or cancel_on_head or (bool(local) and same_head == 0) else 0
    )
    return lines, code


def merge(paths):
    """逐 workflow 响应合并（每个文件一条 runs JSON）；任一不可解析即拒。"""
    runs = []
    for path in paths:
        try:
            runs.extend(load_runs(path))
        except Exception as e:
            raise ValueError(f"{path}: {e}")
    return runs


def filter_branch(runs, branch):
    """只留 `head_branch == branch` 的 run（批608）。

    为什么需要客户端过滤：GitHub 的 `runs?branch=` 与 `workflow/runs?branch=`
    索引实测比无过滤全局列表滞后 30min+，刚推送的头会被误报"尚无 run"；全局
    列表一次请求即可见新 run，按 head_branch 过滤后才进判据。缺 head_branch
    的 run（标签/外部触发）不属本分支巡检面，一并滤掉。
    """
    return [r for r in runs if r.get("head_branch") == branch]


def red_runs(runs):
    """最新一条判红的 workflow → (run_id, name, head7)，作业级点名的取数清单。"""
    out = []
    for name, run in latest_by_name(runs).items():
        if run.get("conclusion") in RED:
            out.append((
                str(run.get("id") or ""),
                name,
                (run.get("head_sha") or "")[:7],
            ))
    return sorted(out)


def latest_head(name, runs):
    """某 workflow 最新一条 run 的 head_sha（空串 = 没有该 workflow 的 run）。

    用途（批536）：判断本地头是否已在该 workflow 上留下 run，还是仍停在上一头。
    逐 workflow 取数而不是数"本地头共有几条 run"：索引按 workflow 分别滞后（实测
    同一次推送里 hosts 已落本地头，gate/platforms/integration 仍停在旧头），总数
    非零会把半覆盖读成覆盖。
    """
    run = latest_by_name(runs).get(name)
    return (run.get("head_sha") or "") if run else ""


def latest_status(name, runs):
    """某 workflow 最新一条 run 的 status（空串 = 没有该 workflow 的 run）。

    用途（批530）：刚起的 run 的 jobs 列表可能还是空的——逐腿配对会把五条腿全报
    MISSING，"还没展开"被读成"腿没跑"。调用方据此把"未收口且零作业"与"真缺腿"
    分开；收口后仍零作业属异常，照旧按缺腿计。参数序与 latest_head/latest_id 统一
    （批550 顺手收口：三件同形）。
    """
    run = latest_by_name(runs).get(name)
    return (run.get("status") or "") if run else ""


def latest_id(name, runs):
    """按 workflow 名取最新一条 run 的 id（空串 = 没找到）。"""
    run = latest_by_name(runs).get(name)
    return str(run.get("id") or "") if run else ""


def slow_job(doc):
    """jobs 响应 → (最慢作业名, 分钟, 未完成作业名列表, 其中仍在排队的个数)。

    用途是把"流水线流畅度"变成每拍可见（批486）：platforms 的墙钟由最慢腿决定，
    而最慢腿此前只在作业页面可见。ESP32 腿实测 18 分钟、注解 `cargo_cache=hit`
    且 `target=4.6G`——慢在编译量本身而非缓存失效，故不缓存 target 树（4.6 GB
    上传下载净亏）也不拆 job（每 job 重编依赖翻倍）。
    第三项（批526 计数，批531 点名）是"这个值是否终值、还差谁"的信号：run 未收口
    时最慢腿可能还在跑，半程读数会随腿陆续完成而抬升；把未完成作业名一并带回，
    读者一眼知道卡在哪条腿，不必再翻作业页面。
    第四项（批534）：未完成 ≠ 已在跑——`status=queued` 是 runner 还没分配（容量），
    与"编译慢"是两种卡法，只看耗时无法区分，故把排队数单列。已收口但没有起止
    时间的作业（skipped）不算未完成：它没有执行，不该出现在"还差谁"里。
    """
    best = ("", 0.0)
    pending = []
    queued = 0
    for job in doc.get("jobs", []):
        start, end = job.get("started_at"), job.get("completed_at")
        if not start or not end:
            if job.get("status") != "completed":
                pending.append(job.get("name") or "?")
                if job.get("status") == "queued":
                    queued += 1
            continue
        try:
            minutes = (_parse_utc(end) - _parse_utc(start)).total_seconds() / 60
        except ValueError:
            continue
        if minutes > best[1]:
            best = (job.get("name") or "", minutes)
    return best[0], best[1], pending, queued


def _parse_utc(text):
    """GitHub 时间戳（`%Y-%m-%dT%H:%M:%SZ`）→ aware UTC datetime；坏格式抛 ValueError。"""
    return datetime.datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(
        tzinfo=datetime.timezone.utc)


