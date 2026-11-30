#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""追踪面内部引用可解析门（2026-11-30 批430，⑬ 仓面卫生的第五条）。

为什么：按职责把源文件搬层时，`include_str!`/`include_bytes!` 的相对路径不会随
搬动自动修正，而它是编译期才炸的错——批429 把 profile 夹具从 `tests.rs` 搬到
`tests/fixtures.rs`，7 处 testdata 与 1 处 contracts 路径落空，gate/integration
与两条 host 腿同拍红。本门把"搬完文件忘改路径"在推送前的 ⑬ 步显形。

判据：`git ls-files '*.rs'` 逐个扫纯字符串字面量的 include 引用，按所在文件目录
解析；缺件即红并逐条点名。宏拼接形态（含 `concat!`/变量）不进入扫面——那不是
静态路径。扫面打空按 fail-closed 红。

退出码：0 = 全部可解析；1 = 有缺件或扫面打空；2 = git 不可用（未定）。
"""

import os
import re
import subprocess
import sys

PAT = re.compile(r'include_(?:str|bytes)!\s*\(\s*"([^"]+)"\s*\)')


def main():
    try:
        out = subprocess.run(
            ["git", "ls-files", "*.rs"], capture_output=True, text=True, check=True
        ).stdout
    except (OSError, subprocess.CalledProcessError) as e:
        print(f"include 路径门：git ls-files 失败（{e}）", file=sys.stderr)
        return 2
    files = out.split()
    if not files:
        print("include 路径门：扫面打空（fail-closed）", file=sys.stderr)
        return 1
    total = 0
    bad = []
    for f in files:
        with open(f, encoding="utf-8", errors="ignore") as fh:
            text = fh.read()
        for m in PAT.finditer(text):
            total += 1
            path = os.path.normpath(os.path.join(os.path.dirname(f), m.group(1)))
            if not os.path.exists(path):
                bad.append(f"{f}: {m.group(1)}（解析为 {path}）")
    if bad:
        for line in bad:
            print(f"include 路径缺件 {line}", file=sys.stderr)
        print(f"include 路径门：{len(bad)} 处缺件（共 {total} 处引用）", file=sys.stderr)
        return 1
    print(f"include 路径门：{total} 处引用全部可解析")
    return 0


if __name__ == "__main__":
    sys.exit(main())
