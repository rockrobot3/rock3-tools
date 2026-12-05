#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""死码豁免账（批699，门 ⑪）：`#[allow(dead_code)]` 必须逐项有理由与解除条件。

为什么要一条门：`#[allow(dead_code)]` 是唯一能把"没人用"合法化的写法，一旦随手
加上，编译器再也帮不了读者判断"这是骨架、是共享件、还是忘了删"。批688 的人工
审计结论（12 处全保留）没有机器载体，下一个人再加一处不会有任何提示。

口径：
- 只记**无条件**豁免 `#[allow(dead_code)]`。`cfg_attr(not(...), allow(dead_code))`
  是平台条件编译（非 unix 目标上字段不可达），不是死码，不进账。
- 账在 `tools/ci/baseline/dead-code-ledger.txt`，行形
  `<文件> <条数> | <理由> | <解除条件>`；理由与解除条件都不许空。
- 判据是**逐文件条数相等**（不是总数相等）：总数相等会掩盖"这文件少一处、那文件
  多一处"的搬家。账缺项、源码多出、条数不符任一即红；账打空即门禁失效。

用法：dead_code.py [--root <仓根>] [--self-test]
"""

import os
import re
import subprocess
import sys

LEDGER = "tools/ci/baseline/dead-code-ledger.txt"
# 无条件豁免：# 之后可有行内注释；带 cfg_attr 的行不算。内层属性 `#![allow(dead_code)]`
# （整文件/整 crate 豁免，如测试支撑件）同属豁免，一并计数——漏了它账实就永远对不上。
ALLOW = re.compile(r"^\s*#!?\[allow\(dead_code\)\]")
CFG_ALLOW = re.compile(r"cfg_attr\([^)]*allow\(dead_code\)")
ROW = re.compile(r"^(\S+)\s+(\d+)\s*\|\s*(.+?)\s*\|\s*(.+?)\s*$")


def _files(root):
    out = subprocess.run(
        ["git", "ls-files", "*.rs"], cwd=root, capture_output=True, text=True, check=True
    )
    return [f for f in out.stdout.splitlines() if f]


def scan(root):
    """源码实测 → {文件: 无条件豁免条数}（只收 >0 的文件）。"""
    got = {}
    for rel in _files(root):
        try:
            lines = open(os.path.join(root, rel), encoding="utf-8", errors="ignore").read().splitlines()
        except OSError as e:
            print(f"FAIL  ⑪ 读取失败 {rel}: {e}", file=sys.stderr)
            sys.exit(1)
        n = sum(1 for ln in lines if ALLOW.match(ln) and not CFG_ALLOW.search(ln))
        if n:
            got[rel] = n
    return got


def _row(line, no):
    """账本单行 → ((文件, 条数), "") 或 (None, 问题串)；两类坏行各报各的。"""
    m = ROW.match(line)
    if not m:
        return None, f"{LEDGER}:{no} 行形不合（应为 <文件> <条数> | <理由> | <解除条件>）"
    rel, n, why, when = m.group(1), int(m.group(2)), m.group(3), m.group(4)
    if not why or not when:
        return None, f"{LEDGER}:{no} 理由或解除条件为空"
    return (rel, n), ""


def ledger(root):
    """账本 → ({文件: 条数}, [问题])；缺文件/坏行都进问题表（fail-closed）。"""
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
        rel, n = item
        if rel in rows:
            bad.append(f"{LEDGER}:{no} 文件重复登记：{rel}")
        rows[rel] = n
    return rows, bad


def compare(got, want):
    """逐文件条数比对 → 问题行表（空 = 一致）。"""
    msgs = []
    for rel in sorted(set(got) | set(want)):
        a, b = got.get(rel, 0), want.get(rel, 0)
        if a == b:
            continue
        if b == 0:
            msgs.append(f"源码有豁免但账本没记：{rel}（{a} 处）——给出理由与解除条件")
        elif a == 0:
            msgs.append(f"账本记了但源码已无豁免：{rel}（账 {b} 处）——同批删账")
        else:
            msgs.append(f"条数不符：{rel} 源码 {a} / 账本 {b}")
    return msgs


def check(root):
    want, bad = ledger(root)
    if want is None:
        return False, bad
    if not want and not bad:
        return False, ["账本打空（门禁失效，不放行）"]
    got = scan(root)
    if not got:
        return False, ["源码零命中 `#[allow(dead_code)]`——账本却非空，口径或扫描失效"]
    msgs = bad + compare(got, want)
    if msgs:
        return False, msgs
    total = sum(want.values())
    return True, [f"死码豁免 {total} 处 / {len(want)} 文件，逐项有理由与解除条件"]


def _self_test():
    """四例：一致 / 源码多出 / 账本多余 / 行形坏（全部喂临时目录，不触网）。"""
    import tempfile

    ok = 0

    def case(name, rs, led, want):
        nonlocal ok
        with tempfile.TemporaryDirectory() as td:
            os.makedirs(os.path.join(td, "src"), exist_ok=True)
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
        print(("PASS  " if hit else "FAIL  ") + "dead_code/" + name)
        ok += 0 if hit else 1

    src = {"src/a.rs": "#[allow(dead_code)]\nfn x() {}\n"}
    led_ok = "src/a.rs 1 | 骨架待接线 | 后端批接线后移除\n"
    case("账实一致", src, led_ok, True)
    case("源码多出", {"src/a.rs": "#[allow(dead_code)]\n#[allow(dead_code)]\nfn x() {}\n"},
         led_ok, False)
    case("账本多余", src, "src/a.rs 1 | r | t\nsrc/b.rs 1 | r | t\n", False)
    case("行形坏", src, "src/a.rs 1 | 只有理由\n", False)
    case("cfg_attr 不进账",
         {"src/a.rs": "#[cfg_attr(not(unix), allow(dead_code))]\nfn x() {}\n"}, led_ok, False)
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
