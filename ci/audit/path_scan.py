#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""规则正文/回执的本机路径窄扫：剥代码块与行内代码后，仍命中的行逐条点名。

为什么单独一件：`rock3-docs/process/conventions.md` 与
`rock3-docs/process/conventions-receipts.md` 要在反例书写里引用被禁模式
（`/Users/<名>/`、`trae_projects`、`C:\\Users\\`），此前整文件排除在 ⑬ 本机路径
扫描之外——真实本机路径写进这两份文件即静默放过（批447）。剥码语义是**单点**
`md_prose.py`（围栏代码块整段、行内代码按等长反引号配对、可跨行）：逐字符开关会在
正文出现不成对字面反引号时整段错位（批447 实测），⑤ 的逐行 sed 也会把跨行代码
里的链接误报（批454）。代码外的命中与其它追踪文件同罪，逐行打印
`file:line:content`。

退出码：0 = 无命中；1 = 有命中（逐行打印）；2 = 文件读取失败（fail-closed）。
`--self-test` 用夹具钉住扫面语义（围栏/行内/跨行放行、裸路径命中、未配对反引号五例），不读仓。
"""

import pathlib
import re
import sys

from md_prose import strip_code

FILES = [
    "rock3-docs/docs-rock/process/conventions.md",
    "rock3-docs/docs-rock/process/conventions-receipts.md",
]
BANNED = re.compile(r"/Users/[A-Za-z0-9._-]+/|trae_projects|C:\\Users\\")


def scan_text(text):
    """剥代码后逐行匹配；返回 [(行号, 内容)]。"""
    return [
        (i, line.strip()[:160])
        for i, line in enumerate(strip_code(text).splitlines(), 1)
        if BANNED.search(line)
    ]


def self_test():
    """五例：围栏代码块与行内代码（含跨行）放行；裸路径与未配对反引号后的裸路径命中。"""
    cases = (
        ("围栏代码块放行", "```\n/Users/a/b\n```\n", 0),
        ("行内代码放行", "示例 `/Users/a/b` 与 `trae_projects`\n", 0),
        ("跨行行内代码放行", "`开始\n/Users/a/b\n结束`\n", 0),
        ("裸路径命中", "泄漏 /Users/a/b\n", 1),
        ("未配对反引号不吞路径", "单个 ` 后\n/Users/a/b\n", 1),
    )
    ok = True
    for label, text, want in cases:
        got = len(scan_text(text))
        passed = got == want
        ok = ok and passed
        print(("PASS  " if passed else "FAIL  ") + f"路径窄扫自检：{label}（命中 {got}/{want}）")
    return 0 if ok else 1


def main():
    if "--self-test" in sys.argv[1:]:
        return self_test()
    root = pathlib.Path(__file__).resolve().parents[3]
    bad = 0
    for rel in FILES:
        p = root / rel
        try:
            text = p.read_text(encoding="utf-8")
        except OSError as e:
            print(f"读取失败 {rel}: {e}", file=sys.stderr)
            return 2
        for i, content in scan_text(text):
            print(f"{rel}:{i}:{content}")
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
