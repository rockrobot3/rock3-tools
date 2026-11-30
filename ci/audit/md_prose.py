#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Markdown 剥码单点：围栏代码块整段、行内代码按等长反引号配对（可跨行）。

为什么独立一件：⑤ 文档门（`steps/5.sh`）与 ⑬ 仓面卫生（`audit/path_scan.py`）
都要"看渲染面里真正是正文/链接/路径的部分"，此前各写一套——⑤ 用逐行 sed，
多行行内代码里的 `](...)` 会被当成链接误报（批454 实测）；⑬ 用逐字符开关，
长文件里一个不成对反引号就整段错位（批447 实测）。本单点按 markdown 语义剥：
① 围栏（``` / ~~~）成对切换整段剥；② 行内代码按**等长反引号**配对（正则反引用、
DOTALL，可跨行），替换为等量换行保持行号；③ 未配对反引号不吞其后正文。

用法：
  md_prose.py --links <md>    打印正文里的相对链接目标（每行一个；排除外链/锚点/
                             绝对路径，与 ⑤ 原口径一致）
退出码：0 = 输出完成；2 = 读取失败。
"""

import pathlib
import re
import sys

FENCE = re.compile(r"^\s*(```|~~~)")
INLINE = re.compile(r"(`+)(.+?)\1", re.S)
LINK = re.compile(r"\]\(([^)]+)\)")


def strip_code(text):
    """剥围栏代码块与行内代码；换行原样保留，行号可直接对回原文。"""
    lines, fenced = [], False
    for line in text.splitlines():
        if FENCE.match(line):
            fenced = not fenced
            lines.append("")
            continue
        lines.append("" if fenced else line)
    prose = "\n".join(lines)

    def blank(m):
        return "\n" * m.group(0).count("\n")

    return INLINE.sub(blank, prose)


def link_targets(text):
    """正文里的相对链接目标（与 ⑤ 历史口径：去 #锚点与标题，排除外链与 / 开头）。"""
    out = []
    for m in LINK.finditer(strip_code(text)):
        target = m.group(1).split("#")[0].strip().split(" ")[0]
        if not target or target.startswith(("http:", "https:", "mailto:", "/")):
            continue
        out.append(target)
    return out


def main():
    if len(sys.argv) != 3 or sys.argv[1] != "--links":
        print("用法: md_prose.py --links <md>", file=sys.stderr)
        return 2
    path = pathlib.Path(sys.argv[2])
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as e:
        print(f"读取失败 {path}: {e}", file=sys.stderr)
        return 2
    for target in link_targets(text):
        print(target)
    return 0


if __name__ == "__main__":
    sys.exit(main())
