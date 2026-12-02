#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""CI 漂红判据（机制单点，2026-11-27 批172 自 ci-status.sh 拆出）。

输入：Actions runs 列表 JSON + 本地头 sha；输出：逐 workflow 结论行与退出码。
判据口径（与 tools/ci/README.md 同文）：
  0 = 各 workflow 最新一条均 success（cancelled 不落在本地头时不算红：同 ref 新推送
      由并发组取消，结论由下一拍覆盖）
  1 = 任一 workflow 最新一条 failure / timed_out / action_required / stale
  2 = 任一最新一条仍在跑、本地头没有任何 run、或**本地头的最新一条被取消**
      （未定不冒充绿）

为什么"本地头被取消"必须报未定（2026-11-30 批424 根因）：并发组 cancel-in-progress
会把同 ref 的旧 run 取消；若取消后没有后续推送，本地头就没有任何完成结论，而旧实现
只按"有没有红"判，cancelled 落到 0——正好把"没人验证过"报成绿。取消只允许由"更新的
本地头 run"覆盖，不允许直接充当结论。

为什么要"任一仍在跑"而不是只看本地头的 run：纯文档提交会被 paths-ignore 跳过，
本地头没有 run，而上一头的平台腿可能还没跑完——那时代码结论未定，报 0 就是冒充
（2026-11-27 批172 实测：头绿 + 上一头 platforms in_progress 曾得退出 0）。

--merge 模式（2026-11-30 批399）：把逐 workflow 取的"各自最新一条"响应合并成
一份 runs JSON 再判。根因——单请求按分支取最近 N 条时，连续推送（每拍 3 条 run）
会把小时级的 buildroot run 挤出窗口，巡检对它失明（实测 4 次推送后仍 in_progress
的 image job 已不在最近 10 条里，巡检报 OK）。

--red-runs / --red-jobs（2026-11-30 批440）：workflow 结论只说"这条腿红了"，
"哪条作业/哪个步骤红"要人工翻页面（job 日志需鉴权，作业列表匿名可读）。前者从
合并后的 runs 响应导出判红 run 的 (id, workflow, head) 取数清单；后者从
`runs/{id}/jobs` 响应点名红作业与失败步骤名，**并单列 `cancelled` 作业**
（批466：runner 未获取时 steps 为空，外部取消不得伪装成"列表尚未更新"）。
--classify（批471）把"红 run 的作业响应"分成真失败 / 仅取消两类：只有取消时
覆盖未发生，巡检计未定（rc=2）而不是红。--chip-legs / --latest-id（批479）补
"五芯片具名腿实际执行"面：run 绿只证明跑过的都绿，这两条证明该跑的腿确实在
jobs 里跑过——缺腿（不在列表）与 skipped（在列表但条件跳过）都算没跑，巡检
计未定。取数由 ci-status 默认触发（`--no-chips` 仅在限额应急时跳过）。--slow-job
（批486）从同一份 jobs 响应取最慢作业的耗时，把"流水线流畅度"变成每拍可见——
platforms 的墙钟由最慢腿决定（ESP32 腿实测 18 分钟且 `cargo_cache=hit`，慢在
`target=4.6G` 的编译量本身）。三组判据都住本模块，取数留在 ci-status.sh，
作业级取数只在 rc=1 时触发（匿名限额只在红时花）。批534 补两处"卡法"信息：
verdict 的未收口行注记 `status`（queued = 尚未分配 runner），slow-job 在未完成
作业里单列仍在排队的个数——"等容量"与"编译慢"处置入口不同，不能同形显示。
--latest-head（批536）取某 workflow 最新一条 run 的 head：巡检逐条核对"本地头
是否已在该 workflow 上留下 run"，取代"数本地头共有几条 run"的粗口径——索引按
workflow 分别滞后时，后者会把半覆盖读成覆盖。批572 给未收口行补"已运行 Nm"
（created_at 零额外请求）；卡点面（--stuck/--busy-job）按职责住 ci_busy.py。
"""

import datetime
import json
import sys

RED = {"failure", "timed_out", "action_required", "stale"}

# 五芯片具名腿（批479）：显示名前缀即判据锚。改名必须同批改这里——漏改的表现是
# "巡检报缺腿"，比"腿悄悄没了仍报绿"安全（workflows_audit 钉矩阵键，不钉显示名）。
CHIP_LEGS = (
    "cross / 英特尔 / AMD",
    "cross / 瑞芯微",
    "cross / 进迭时空",
    "esp32-gates / ESP32（classic）",
    "esp32-gates / ESP32-S3",
)


def load_runs(path):
    with open(path, encoding="utf-8") as f:
        doc = json.load(f)
    if "workflow_runs" not in doc:
        raise ValueError(doc.get("message", "缺 workflow_runs"))
    return doc["workflow_runs"]


def latest_by_name(runs):
    latest = {}
    for run in runs:
        name = run.get("name") or "?"
        cur = latest.get(name)
        if cur is None or (run.get("created_at") or "") > (cur.get("created_at") or ""):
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


def verdict(runs, local, now=None):
    latest = latest_by_name(runs)
    lines, has_red, has_pending, same_head = [], 0, 0, 0
    cancel_on_head = 0
    for name in sorted(latest):
        run = latest[name]
        on_head = bool(local) and (run.get("head_sha") or "") == local
        same_head += 1 if on_head else 0
        pending = (run.get("status") or "?") != "completed"
        has_pending |= 1 if pending else 0
        has_red |= 1 if run.get("conclusion") in RED else 0
        if on_head and mark(run) == "CANCELLED":
            cancel_on_head = 1
        note = pending_note(run)
        if pending:
            age = run_age(run, now)
            if age >= 0:
                note += f"，已运行 {age}m"
        tag = "  <- 本地头" if on_head else ""
        lines.append(
            f"{mark(run):9} {name:12} conclusion={(run.get('conclusion') or '-'):12}"
            f" head={(run.get('head_sha') or '')[:7]}{tag}{note}"
        )
    if local and same_head == 0:
        lines.append(f"ci-status: 本地头 {local[:7]} 尚无 run（未推送、刚推送或全被 paths-ignore 跳过）")
    if cancel_on_head:
        lines.append("ci-status: 本地头最新一条被取消——取消不是结论，等后续推送补覆盖")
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


def red_jobs(doc):
    """jobs 响应 → (job 名, [失败步骤名], 结论)；收红与取消两类。

    取消作业必须点名（2026-12-01 批466）：runner 未被获取时 job 结论是
    cancelled 且 steps 为空（实测注解 "The job was not acquired by Runner of
    type hosted"），旧实现只收 RED，巡检会打印"作业级未命中"——把外部容量
    问题伪装成"列表尚未更新"。调用方按第三列区分"红作业"与"外部取消"。
    """
    if "jobs" not in doc:
        raise ValueError(doc.get("message", "缺 jobs"))
    out = []
    for job in doc.get("jobs", []):
        conc = job.get("conclusion")
        if conc not in RED and conc != "cancelled":
            continue
        steps = [
            s.get("name") or "?"
            for s in job.get("steps", [])
            if s.get("conclusion") in RED
        ]
        out.append((job.get("name") or "?", steps, conc or "?"))
    return sorted(out)


def classify_jobs(doc):
    """红 run 的作业响应 → 0=有真失败；2=只有取消（覆盖未发生）；1=无可判作业。

    取消不是结论（2026-12-01 批471）：runner 未获取或上游失败连带都会把 run 的
    结论拉成 failure，但没有任何作业给出失败步骤——那是"没人跑完"，不是"跑红了"。
    巡检据此把外部取消计未定（rc=2），覆盖仍算缺失、不冒充绿。
    """
    if "jobs" not in doc:
        raise ValueError(doc.get("message", "缺 jobs"))
    has_fail = False
    has_cancel = False
    for job in doc.get("jobs", []):
        conc = job.get("conclusion")
        if conc in RED:
            has_fail = True
        elif conc == "cancelled":
            has_cancel = True
    if has_fail:
        return 0
    if has_cancel:
        return 2
    return 1


def chip_legs(doc):
    """jobs 响应 → (已见腿, [(缺失腿, 原因)])；原因 ∈ {MISSING, SKIPPED}。

    run 结论绿只说明"跑过的都绿"，不说明"该跑的都跑了"——腿被矩阵裁剪或改名
    时 jobs 里没有它（MISSING）；job 级 `if:` 为假时它存在但 conclusion=skipped
    （SKIPPED），两者都没执行。在跑（conclusion 为空）算已见：由 run verdict
    负责"未跑完"，本判据只管"有没有这条腿"（批479）。
    """
    if "jobs" not in doc:
        raise ValueError(doc.get("message", "缺 jobs"))
    jobs = doc.get("jobs", [])
    seen, missing = [], []
    for leg in CHIP_LEGS:
        concs = [j.get("conclusion") for j in jobs
                 if (j.get("name") or "").startswith(leg)]
        if not concs:
            missing.append((leg, "MISSING"))
        elif all(c == "skipped" for c in concs):
            missing.append((leg, "SKIPPED"))
        else:
            seen.append(leg)
    return seen, missing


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


def _usage():
    """用法（未知/缺参时打印，退出码 2 与判据的"未定"一致）。"""
    print(
        "用法: ci_verdict.py <runs.json> <本地头 sha|空> | --merge <runs.json>... "
        "| --red-runs <runs.json> | --red-jobs <jobs.json> | --classify <jobs.json> "
        "| --chip-legs <jobs.json> | --slow-job <jobs.json> | --latest-id <workflow> <runs.json> "
        "| --latest-head <workflow> <runs.json> | --latest-status <workflow> <runs.json>",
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


def _cmd_verdict(path, local):
    """默认面：各 workflow 最新一条的结论行 + 退出码（0 绿 / 1 红 / 2 未定）。"""
    runs = _runs(path)
    if runs is None:
        return 2
    lines, code = verdict(runs, local)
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
    "--classify": _cmd_classify,
    "--chip-legs": _cmd_chip_legs,
    "--slow-job": _cmd_slow_job,
}


def main():
    """只做路由（批550：原 112 行九分支拆为每子命令一个短处理器）。"""
    cmd, args = (sys.argv[1], sys.argv[2:]) if len(sys.argv) > 1 else ("", [])
    if cmd == "--merge" and args:
        return _cmd_merge(args)
    if cmd in _ONE_ARG and len(args) == 1:
        return _ONE_ARG[cmd](args[0])
    if cmd in _LATEST_FNS and len(args) == 2:
        return _cmd_latest(_LATEST_FNS[cmd], args[0], args[1])
    if cmd and not cmd.startswith("--") and len(args) == 1:
        return _cmd_verdict(cmd, args[0])
    return _usage()


if __name__ == "__main__":
    sys.exit(main())
