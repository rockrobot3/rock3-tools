#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""豁免账（批699/700，门 ⑪）：`#[allow(dead_code)]` 与 `#[allow(unused_imports)]`
必须逐项有理由与解除条件。

为什么要一条门：这两种 allow 是唯一能把"没人用"合法化的写法，一旦随手加上，
编译器再也帮不了读者判断"这是骨架、是共享件、还是忘了删"。批688 的人工审计
结论（12 处全保留）没有机器载体，下一个人再加一处不会有任何提示。

口径：
- 只记**无条件**豁免。`cfg_attr(not(...), allow(dead_code))` 是平台条件编译
  （非 unix 目标上字段不可达），不是死码，不进账。
- 账在 `tools/ci/baseline/allow-ledger.txt`，行形
  `<文件> <kind> <条数> | <理由> | <解除条件>`，kind ∈ `dead_code` /
  `unused_imports`；理由与解除条件都不许空。
- 判据是**逐文件逐 kind 条数相等**（只看总数会掩盖"这文件少一处、那文件多一处"
  的搬家）。账缺项、源码多出、条数不符任一即红；账打空即门禁失效。

用法：allow_ledger.py [--root <仓根>] [--self-test]
"""

import os
import re
import subprocess
import sys

LEDGER = "tools/ci/baseline/allow-ledger.txt"
# 两类豁免：`#` 之后可有行内注释；带 cfg_attr 的行不算。内层属性
# `#![allow(...)]`（整文件豁免，如测试支撑件）同属豁免，一并计数。
PATTERNS = {
    "dead_code": re.compile(r"^\s*#!?\[allow\(dead_code\)\]"),
    "unused_imports": re.compile(r"^\s*#!?\[allow\(unused_imports\)\]"),
}
CFG = re.compile(r"cfg_attr\([^)]*allow\(")
ROW = re.compile(r"^(\S+)\s+(dead_code|unused_imports)\s+(\d+)\s*\|\s*(.+?)\s*\|\s*(.+?)\s*$")


def _files(root):
    out = subprocess.run(
        ["git", "ls-files", "*.rs"], cwd=root, capture_output=True, text=True, check=True
    )
    return [f for f in out.stdout.splitlines() if f]


def scan(root):
    """源码实测 → {(文件, kind): 条数}（只收 >0 的项）。"""
    got = {}
    for rel in _files(root):
        try:
            lines = open(os.path.join(root, rel), encoding="utf-8", errors="ignore").read().splitlines()
        except OSError as e:
            print(f"FAIL  ⑪ 读取失败 {rel}: {e}", file=sys.stderr)
            sys.exit(1)
        for kind, pat in PATTERNS.items():
            n = sum(1 for ln in lines if pat.match(ln) and not CFG.search(ln))
            if n:
                got[(rel, kind)] = n
    return got


def _row(line, no):
    """账本单行 → ((文件, kind, 条数), "") 或 (None, 问题串)。"""
    m = ROW.match(line)
    if not m:
        return None, f"{LEDGER}:{no} 行形不合（应为 <文件> <kind> <条数> | <理由> | <解除条件>）"
    rel, kind, n, why, when = m.group(1), m.group(2), int(m.group(3)), m.group(4), m.group(5)
    if not why or not when:
        return None, f"{LEDGER}:{no} 理由或解除条件为空"
    return (rel, kind, n), ""


def ledger(root):
    """账本 → ({(文件, kind): 条数}, [问题])；缺文件/坏行都进问题表（fail-closed）。"""
    path = os.path.join(root, LEDGER)
    if not os.path.isfile(path):
        return None, [f"账本缺位：{LEDGER}"]
    rows, bad = {}, []
    for no, raw in enumerate(open(path, encoding="utf-8").read().splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        item, msg = _row(line, no)
        if msg:
            bad.append(msg)
            continue
        rel, kind, n = item
        if (rel, kind) in rows:
            bad.append(f"{LEDGER}:{no} 重复登记：{rel} {kind}")
        rows[(rel, kind)] = n
    return rows, bad


def compare(got, want):
    """逐文件逐 kind 比对 → 问题行表（空 = 一致）。"""
    msgs = []
    for key in sorted(set(got) | set(want)):
        rel, kind = key
        a, b = got.get(key, 0), want.get(key, 0)
        if a == b:
            continue
        if b == 0:
            msgs.append(f"源码有豁免但账本没记：{rel} {kind}（{a} 处）——给出理由与解除条件")
        elif a == 0:
            msgs.append(f"账本记了但源码已无豁免：{rel} {kind}（账 {b} 处）——同批删账")
        else:
            msgs.append(f"条数不符：{rel} {kind} 源码 {a} / 账本 {b}")
    return msgs


def check(root):
    want, bad = ledger(root)
    if want is None:
        return False, bad
    if not want and not bad:
        return False, ["账本打空（门禁失效，不放行）"]
    got = scan(root)
    if not got:
        return False, ["源码零命中豁免——账本却非空，口径或扫描失效"]
    msgs = bad + compare(got, want)
    if msgs:
        return False, msgs
    total = sum(want.values())
    return True, [f"豁免 {total} 处 / {len(want)} 项（文件×kind），逐项有理由与解除条件"]


def _self_test():
    """五例：一致 / 源码多出 / 账本多余 / 行形坏 / cfg_attr 不进账（临时目录，不触网）。"""
    import tempfile

    ok = 0

    def case(name, rs, led, want):
        nonlocal ok
        with tempfile.TemporaryDirectory() as td:
            os.makedirs(os.path.join(td, "tools/ci/baseline"), exist_ok=True)
            for rel, text in rs.items():
                p = os.path.join(td, rel)
                os.makedirs(os.path.dirname(p), exist_ok=True)
                open(p, "w", encoding="utf-8").write(text)
            open(os.path.join(td, LEDGER), "w", encoding="utf-8").write(led)
            subprocess.run(["git", "init", "-q"], cwd=td, check=True)
            subprocess.run(["git", "add", "-A"], cwd=td, check=True)
            got, _ = check(td)
        hit = got == want
        print(("PASS  " if hit else "FAIL  ") + "allow_ledger/" + name)
        ok += 0 if hit else 1

    src = {"src/a.rs": "#[allow(dead_code)]\nfn x() {}\n"}
    led_ok = "src/a.rs dead_code 1 | 骨架待接线 | 后端批接线后移除\n"
    case("账实一致", src, led_ok, True)
    case("源码多出", {"src/a.rs": "#[allow(dead_code)]\n#[allow(dead_code)]\nfn x() {}\n"},
         led_ok, False)
    case("账本多余", src, led_ok + "src/b.rs unused_imports 1 | r | t\n", False)
    case("行形坏", src, "src/a.rs 1 | 只有理由\n", False)
    case("cfg_attr 不进账",
         {"src/a.rs": "#[cfg_attr(not(unix), allow(dead_code))]\nfn x() {}\n"}, led_ok, False)
    case("两类分账",
         {"src/a.rs": "#[allow(unused_imports)]\npub use x::*;\n"},
         "src/a.rs unused_imports 1 | r | t\n", True)
    return 0 if ok == 0 else 1


def main():
    args = sys.argv[1:]
    if "--self-test" in args:
        return _self_test()
    root = "."
    if "--root" in args:
        root = args[args.index("--root") + 1]
    ok, msgs = check(root)
    if ok:
        print(f"PASS  ⑪ {msgs[0]}")
        return 0
    for m in msgs:
        print(f"FAIL  ⑪ {m}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
