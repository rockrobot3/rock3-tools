#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""镜像面清单双源判等（批480）：buildroot.yml 的 push.paths 与
buildroot-scope.sh 的 rr3_scope_hit 必须同集。

为什么需要它：两份清单手工维护（脚本注释写着"两处同改"），漂移后果不对称——
paths 少一项 = 该路径改动不触发 buildroot，scope 判定也不跑，漏标记完全静默
（批350 假绿形态的变体：run 只跑 dtb 仍报 success）；scope 少一项 = 改动会触发
镜像构建却不要求标记（偏宽松，但说明有人只改了一边）。本判据把"手工同源"变成
机判，gate 全量触发即兜底。只解析两侧文本做集合差，不读提交、不触网。

scope 侧是正则，含 `(tag|verify)` 这类分组——先把分组与顶层 alternation 展开成
字面量集合，再与 paths 逐项比对；展开不出来的形状按字面量处理（fail-closed：
多报一条比如同源更安全）。
"""

import re
from pathlib import Path

YML = Path(".github/workflows/buildroot.yml")
SCRIPT = Path("rock3-tools/ci/platform/buildroot-scope.sh")
PATHS_RE = re.compile(r'^\s+- "?([^"\n]+?)"?\s*$')
SCOPE_RE = re.compile(r"grep -qE '([^']+)'")
# job 正文对脚本的真实引用（批481 第三源）：`bash x.sh` 与裸 `rock3-tools/…/x.sh` 都算。
REF_RE = re.compile(r"(?:bash\s+)?((?:rock3-tools|rock3-base)/[A-Za-z0-9_./-]+\.sh)")
# 引用但有意不在触发面的脚本：必须带理由，否则路径漂移会静默放过。
REF_EXEMPT = {
    "rock3-tools/ci/lib/log-digest.sh": "只做失败归因、不改镜像字节也不参与判据（批458 收窄）",
    "rock3-tools/ci/platform/buildroot-scope.sh":
        "准入判据只决定是否跑镜像、不改镜像字节；自检由 gate scripts 每次跑（批557）",
    "rock3-tools/ci/lib/release-verify.sh":
        "只在 tag 门后的 release 腿跑（needs: image + refs/tags/v*），改它不可能改镜像"
        "字节；其判据由 gate scripts 的 --self-test 每拍执法（批704 收窄）",
}
MAX_EXPAND = 64


def _expand(expr):
    """简单正则 → 字面量集合：展开最内层 `(a|b)` 分组，再切顶层 alternation。"""
    m = re.search(r"\(([^()]*)\)", expr)
    if m:
        out = set()
        for alt in m.group(1).split("|"):
            out |= _expand(expr[:m.start()] + alt + expr[m.end():])
            if len(out) > MAX_EXPAND:
                break
        return out
    parts, cur, depth = [], [], 0
    for ch in expr:
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        if ch == "|" and depth == 0:
            parts.append("".join(cur))
            cur = []
            continue
        cur.append(ch)
    parts.append("".join(cur))
    if len(parts) > 1:
        out = set()
        for p in parts:
            out |= _expand(p)
        return out
    return {expr}


def _literal(branch):
    """分支 → 路径字面量：去锚点、去正则转义、去残余括号。"""
    b = branch.replace("\\", "").lstrip("^").rstrip("$")
    return b.strip("()")


def yml_paths(text):
    """buildroot.yml 的 push.paths → 归一化集合（`x/**` 归一为前缀 `x/`）。"""
    idx = text.find("\n    paths:")
    if idx < 0:
        return set()
    out = set()
    for line in text[idx + len("\n    paths:"):].splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if not line.startswith("      - "):
            break
        m = PATHS_RE.match(line)
        if m:
            item = m.group(1).strip()
            out.add(item[:-2] if item.endswith("/**") else item)
    return out


def script_scope(text):
    """buildroot-scope.sh 的 rr3_scope_hit 正则 → 归一化路径集合。"""
    m = SCOPE_RE.search(text)
    if not m:
        return set()
    inner = m.group(1)
    if inner.startswith("^(") and inner.endswith(")$"):
        inner = inner[2:-2]
    return {_literal(x) for x in _expand(inner)}


def script_refs(text):
    """buildroot.yml 里真实引用的脚本（跳过注释行：注释提及不是执行）。"""
    out = set()
    for line in text.splitlines():
        if line.lstrip().startswith("#"):
            continue
        out |= {m.group(1) for m in REF_RE.finditer(line)}
    return out


def problems(root):
    """双向差集 ＋ 引用面正向差集；任一侧读不到或解析为空即 fail-closed。"""
    try:
        yml = (root / YML).read_text(encoding="utf-8")
        script = (root / SCRIPT).read_text(encoding="utf-8")
    except OSError as e:
        return [f"镜像面清单判等无法取数（{e}）：{YML} 与 {SCRIPT} 必须在仓内"]
    want, have = yml_paths(yml), script_scope(script)
    bad = []
    if not want:
        bad.append(f"{YML} 解析不到 push.paths（清单前件缺失，判等无从谈起）")
    if not have:
        bad.append(f"{SCRIPT} 解析不到 rr3_scope_hit 正则（镜像面判据前件缺失）")
    for p in sorted(want - have):
        bad.append(f"镜像面清单失配：{YML} 的 paths 有 {p}，{SCRIPT} 未覆盖"
                   "（改动不触发镜像面判定，漏标记静默）")
    for p in sorted(have - want):
        bad.append(f"镜像面清单失配：{SCRIPT} 的镜像面有 {p}，{YML} 的 paths 未列"
                   "（改动跑镜像但不要求标记）")
    for p in sorted(script_refs(yml) - want - set(REF_EXEMPT)):
        bad.append(f"镜像面清单失配：{YML} 的 job 引用 {p}，paths 未列"
                   "（脚本改了不触发镜像；确属归因工具请写进 REF_EXEMPT 并注明理由）")
    return bad
