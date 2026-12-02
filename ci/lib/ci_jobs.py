#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""作业级判据（批575 从 ci_verdict.py 按职责拆出，守 500 行硬线）。

与 ci_verdict 的分工：那边管 runs 面（逐 workflow 结论、合并、取头/状态/耗时），
这里管 jobs 面——红作业点名（含取消）、红 run 分类、五芯片具名腿覆盖。纯函数、
不触网；CLI 仍在 ci_verdict.py（--red-jobs / --red-job-ids / --ann-hint /
--classify / --chip-legs），行为不变。
RED 与 CHIP_LEGS 是两面的共用常量，住本模块（ci_verdict 反向 import，无环）。
"""

import re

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


def red_job_ids(doc):
    """jobs 响应 → [(job 名, run 内 job id)]，只收真红（cancelled 不取）。

    注解根因取数（批588）只对失败作业有价值：取消作业的语义已在 RED-JOB 行
    说清（runner 未获取或上游连带），再打注解只是多烧匿名限额。
    """
    if "jobs" not in doc:
        raise ValueError(doc.get("message", "缺 jobs"))
    out = []
    for job in doc.get("jobs", []):
        if job.get("conclusion") not in RED or job.get("id") is None:
            continue
        out.append((job.get("name") or "?", str(job["id"])))
    return sorted(out)


def ann_hint(doc):
    """annotations 响应 → 信息量最大的 failure 注解单行摘要（无则空串）。

    GitHub 自己会先放一条 `Process completed with exit code 1.`——那是壳的结论，
    不是根因；真正的错误行（编译/断言/拒绝文案）在后续 failure 注解里。故跳过
    通用退出行，其余取最长者。消息常带换行与缩进：压单行并截断 400 字符。
    """
    if not isinstance(doc, list):
        raise ValueError("annotations 响应不是列表")
    generic = re.compile(r"^Process completed with exit code \d+\.?$")
    cands = []
    for a in doc:
        if a.get("annotation_level") != "failure":
            continue
        msg = " ".join(str(a.get("message") or "").split())
        if not msg:
            continue
        title = " ".join(str(a.get("title") or "").split())
        line = f"{title}：{msg}" if title else msg
        cands.append((bool(generic.match(msg)), -len(msg), line))
    if not cands:
        return ""
    return sorted(cands)[0][2][:400]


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
