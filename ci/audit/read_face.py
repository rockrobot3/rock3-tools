#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""生产面整读点门（批823，check.sh ⑨-aa）：运行时/模块面禁止无上界整读文本。

判据：`rock3-base/runtime/**/src/**`、`rock3-base/ota/**/src/**`、`rock3-modules/**/src/**`
与产品工具 `rock3-tools/cli/rr3-ctl`、`rock3-tools/cli/rr3-pack`、板侧 `rock3-tools/firmware/pi-periph-base` 的
`src/**` 生产面
`fs::read_to_string(` 与 `fs::read(` 零命中。测试面按度量门同口径裁除
（`tests/` 目录、`tests.rs`、`test_*.rs`、`testdata/` 与 `#[cfg(test)]` 块）
——夹具读文件不是产品面。为什么钉这两个 API：`File::open` + `take(n)` 是
带帽读（正路），而 `read_to_string`/`read` 的读取量由文件体量决定，一旦落到
守护/模块线程就是内存峰值面（批824 扩到整文件字节读）。
注释与字符串先剥（`metrics_scan.strip_code`），文案里提到 API 不算命中。

判据两族（批837 补导入形态）：① 调用形态 `fs::read_to_string(` / `fs::read(`
零命中；② 导入形态零命中——`use std::fs::read_to_string;` 后裸名调用、
`use std::fs::{read, …};` 组导入、`use std::fs as f;` 别名调用，在调用点文本
上都不再出现 `fs::read`，是同一缺陷的绕过面。`use std::fs;` 本身放行
（目录/元数据操作用得上），只点“把整读 API 直接拉进名字空间”的写法。

用法：read_face.py [--self-test]
"""

import os
import re
import subprocess
import sys

from metrics_scan import production_part, strip_code
from workspace_files import iter_files

CALL = re.compile(
    r"\b(?:std::)?fs::read_to_string\s*\(|\b(?:std::)?fs::read\s*\("
)
# 导入形态兜底（批837）：`use std::fs::read_to_string;` 之后裸名调用、组导入或
# 把 fs 起别名后调用，调用点文本面都不再出现 `fs::read`——这三种写法在生产面
# 同属整读面，在导入处就点名。`use std::fs;` 本身放行（目录/元数据操作仍要用）。
IMPORT = re.compile(
    r"\buse\s+(?:::)?(?:std::)?fs::(?:read_to_string|read)\b"
    r"|\buse\s+(?:::)?(?:std::)?fs::\{[^}]*\bread(?:_to_string)?\b"
    r"|\buse\s+(?:::)?(?:std::)?fs\s+as\s+\w+"
)
PATTERNS = (CALL, IMPORT)
TEST_ONLY = ("test_support.rs", "test_fixtures.rs")


def in_scope(rel):
    """扫面：运行时/模块生产源（`*/src/*.rs`）。"""
    if not rel.endswith(".rs"):
        return False
    if not (
        rel.startswith("rock3-base/runtime/")
        or rel.startswith("rock3-base/ota/")
        or rel.startswith("rock3-modules/")
        or rel.startswith("rock3-tools/cli/rr3-ctl/")
        or rel.startswith("rock3-tools/firmware/pi-periph-base/")
        or rel.startswith("rock3-tools/cli/rr3-pack/")
    ):
        return False
    return "/src/" in rel


def excluded(rel):
    """测试面与生成物路径（与 metrics 同一排除口径）。"""
    return (
        "/tests/" in rel
        or rel.endswith("tests.rs")
        or rel.endswith(TEST_ONLY)
        or "/testdata/" in rel
        or "/target/" in rel
        or "/build/" in rel
    )


def scan_src(src):
    """生产面整读点行号列表（注释/字符串已剥，cfg(test) 块已摘）。

    两族判据：调用形态（`fs::read*`）与导入形态（裸名/组导入/fs 别名）——
    导入形态是批837 的绕过面兜底。"""
    body = production_part(strip_code(src))
    lines = {
        body.count("\n", 0, m.start()) + 1
        for pat in PATTERNS
        for m in pat.finditer(body)
    }
    return sorted(lines)


def scoped_files(root):
    # P4：跨挂载点枚举；in_scope 里的 rock3-base/、rock3-tools/ 前缀在拆叶后仍需被看见。
    return [f for f in iter_files(root, ("*.rs",)) if in_scope(f) and not excluded(f)]


def scan_root(root):
    """返回 (生产源份数, [(相对路径, 行号)])。"""
    files = scoped_files(root)
    hits = []
    for rel in files:
        path = os.path.join(root, rel)
        try:
            src = open(path, encoding="utf-8", errors="ignore").read()
        except OSError as e:
            print(f"FAIL  ⑨-aa 读取失败 {rel}: {e}", file=sys.stderr)
            sys.exit(1)
        hits.extend((rel, line) for line in scan_src(src))
    return len(files), hits


def self_test():
    """自检八例：整读 API 两形与导入三形命中必红；cfg(test)/注释/无关导入不误报。"""
    cases = [
        (
            "生产面命中",
            'fn f(p: &std::path::Path) { let _ = std::fs::read_to_string(p); }',
            1,
        ),
        (
            "整文件字节读命中",
            "fn f(p: &std::path::Path) -> std::io::Result<Vec<u8>> { std::fs::read(p) }",
            1,
        ),
        (
            "cfg(test) 块放行",
            'fn f() {}\n#[cfg(test)]\nmod tests { use super::*; '
            '#[test] fn t() { let _ = std::fs::read_to_string("x"); } }',
            0,
        ),
        ("注释放行", "// std::fs::read_to_string(x)\nfn f() {}\n", 0),
        ("导入裸名必红", "use std::fs::read_to_string;\nfn f() {}\n", 1),
        ("fs 别名必红", "use std::fs as f;\nfn g() {}\n", 1),
        ("组导入含 read 必红", "use std::fs::{read, write};\nfn h() {}\n", 1),
        ("组导入无关必放行", "use std::fs::{File, OpenOptions};\nfn i() {}\n", 0),
    ]
    ok = True
    for name, src, want in cases:
        got = len(scan_src(src))
        good = got == want
        ok = ok and good
        print(f"{'PASS' if good else 'FAIL'}  ⑨-aa 自检：{name}（应 {want}，实得 {got}）")
    return 0 if ok else 1


def main():
    if "--self-test" in sys.argv[1:]:
        return self_test()
    root = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
    ).stdout.strip()
    total, hits = scan_root(root)
    if not total:
        print("FAIL  ⑨-aa 扫面打空（生产源为零，门禁失效）", file=sys.stderr)
        return 1
    if hits:
        for rel, line in hits:
            print(
                f"FAIL  ⑨-aa 生产面整读点 {rel}:{line}"
                "（改用带帽入口；测试面请放 tests/ 或 cfg(test) 块）",
                file=sys.stderr,
            )
        return 1
    print(
        f"PASS  ⑨-aa 生产面整读点 0（{total} 份生产源，read_to_string/read 零命中）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
