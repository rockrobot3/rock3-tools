#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Windows 独立工程覆盖账审计（批738）。

口径：`modules|tools|rock3-base/ota` 下的每个独立 `Cargo.toml` 必须**二选一**——
要么出现在 `hosts.yml` 的 `$roots`（Windows 真实编译），要么在
`rock3-tools/ci/baseline/windows-indep-exclude.txt` 里带理由排除。两向差集、重叠、
账上多余与空理由都点名；新增工程不登记即红，避免"Windows 面静默零覆盖"。

纯文本/文件系统扫描，不做 YAML 解析（与本目录其它审计同口径）。
"""

import pathlib
import re

EXCLUDE = pathlib.Path("rock3-tools/ci/baseline/windows-indep-exclude.txt")
BASES = ("rock3-modules", "rock3-tools", "rock3-base/ota")


def parse_roots(text):
    """取 hosts.yml 里 `$roots = @(` 到 `)` 之间的引号路径。"""
    m = re.search(r"\$roots\s*=\s*@\((.*?)\)", text, re.S)
    return re.findall(r'"([^"]+)"', m.group(1)) if m else []


def _row(no, line):
    """清单一行 → ((路径, 理由), None) 或 (None, 问题)。"""
    parts = [p.strip() for p in line.split("|", 1)]
    if len(parts) != 2 or not parts[0] or not parts[1]:
        return None, f"{EXCLUDE}:{no} 行形不合（应为 <路径> | <理由>）"
    return (parts[0], parts[1]), None


def _push(row, rows, seen):
    """去重后收行；重复路径回问题。"""
    if row[0] in seen:
        return f"{EXCLUDE} 重复路径 {row[0]}"
    seen.add(row[0])
    rows.append(row)
    return None


def parse_excludes(text):
    """清单文本 → ([(路径, 理由)], [问题])；坏行/重复/空理由都进问题。"""
    rows, bad, seen = [], [], set()
    for no, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        row, err = _row(no, line)
        if err:
            bad.append(err)
            continue
        err = _push(row, rows, seen)
        if err:
            bad.append(err)
    return rows, bad


def _decision(p, roots, ex):
    """单个工程的决策问题（None = 恰好落在一边）。"""
    if p in roots and p in ex:
        return f"{p} 同时出现在 Windows 子集与排除账（口径冲突）"
    if p not in roots and p not in ex:
        return f"{p} 未决策：加入 hosts.yml 的 $roots 或登记到 {EXCLUDE}"
    return None


def _extra(projects, roots, ex):
    """账上多余工程与子集重复路径。"""
    out = []
    for p in sorted(set(ex)):
        if p not in projects:
            out.append(f"{EXCLUDE} 列了不存在的工程 {p}")
    for p in sorted(set(roots)):
        if roots.count(p) > 1:
            out.append(f"hosts.yml 的 $roots 重复 {p}")
    return out


def classify(projects, roots, excludes):
    """三向对账：未决策 / 重叠 / 账上多余 / 子集重复。纯函数，自检用。"""
    if not roots:
        return ["hosts.yml 的 Windows 中性子集为空（一个独立工程都没真编）"]
    ex = [p for p, _ in excludes]
    out = []
    for p in sorted(set(projects)):
        msg = _decision(p, roots, ex)
        if msg:
            out.append(msg)
    return out + _extra(projects, roots, ex)


def projects(root):
    """独立工程清单（rock3-modules/base/ota 的直接子目录；tools 按类别多一层）。"""
    out = []
    for base in BASES:
        d = root / base
        if not d.is_dir():
            continue
        out.extend(str(p.parent.relative_to(root)) for p in sorted(d.glob("*/Cargo.toml")))
        if base == "rock3-tools":
            out.extend(str(p.parent.relative_to(root)) for p in sorted(d.glob("*/*/Cargo.toml")))
    return sorted(out)


def problems(root):
    # 只对真实仓生效：自检夹具是临时目录（无 .git），由 selftest_cases 走纯判据。
    if not (root / ".git").exists():
        return []
    wf = root / ".github" / "workflows" / "hosts.yml"
    if not wf.is_file():
        return []  # 缺文件由 REQUIRED_JOBS 统一点名
    ledger = root / EXCLUDE
    if not ledger.is_file():
        return [f"缺 {EXCLUDE}（Windows 覆盖账未立）"]
    rows, bad = parse_excludes(ledger.read_text(encoding="utf-8"))
    return bad + classify(projects(root), parse_roots(wf.read_text(encoding="utf-8")), rows)


def selftest_cases():
    """纯判据用例（不碰真实仓）：返回 [(名称, 是否通过)]。"""
    ps = ["rock3-tools/a", "rock3-tools/b", "rock3-modules/m"]
    ok = classify(ps, ["rock3-tools/a", "rock3-tools/b"], [("rock3-modules/m", "无承载")])
    miss = classify(ps, ["rock3-tools/a"], [("rock3-modules/m", "无承载")])
    clash = classify(ps, ["rock3-tools/a", "rock3-tools/b"], [("rock3-tools/a", "x"), ("rock3-modules/m", "无承载")])
    ghost = classify(ps, ["rock3-tools/a", "rock3-tools/b"], [("rock3-modules/m", "无承载"), ("rock3-tools/ghost", "x")])
    rows, bad = parse_excludes("bad-line\n")
    return [
        ("windows 覆盖账：全决策不报", not ok),
        ("windows 覆盖账：漏决策点名", len(miss) == 1 and "rock3-tools/b" in miss[0]),
        ("windows 覆盖账：重叠点名", len(clash) == 1 and "口径冲突" in clash[0]),
        ("windows 覆盖账：账上多余点名", len(ghost) == 1 and "rock3-tools/ghost" in ghost[0]),
        ("windows 覆盖账：坏行点名", bool(bad) and not rows),
    ]
