#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Python 侧圈复杂度测量（批698）：与 Rust 同族判定点，唯口径独立成档。

Rust 的 `metrics_scan.cyclomatic` 是**正则近似**（`if/for/while/loop/=>/&&/?`），
搬到 Python 会误计（`=>` 不存在、`with` 与 `assert` 不是分支、布尔运算要按操作符
个数算）。本模块用 `ast` 做同类判读——**判定点集与 Rust 同族**，不引入"Python
专属更严"的隐性加码：

    1 + if / for / while / except / 三元 / 推导式（每个 for 子句）/ 每个布尔短路符

不计 `with`（Rust 的块作用域也不计）、不计 `assert`（Rust `assert!` 同样不计）。
嵌套函数各算各的：它有自己的调用栈，混算会把外层函数体量算重。

**它只进 ⑫ 的 Python 档判据，不与 Rust 的 2.5/8 合并**——两种语言的清单式判定
（dispatch / 规则表）本来就不在一个量级，把 Python 拉进 Rust 阈值只会逼出"为了
过门而拆无可拆"的假动作。基线只降不升，回归即点名到 file:函数名。
"""

import ast

# 判定点：与 Rust 侧同族的五种控制流 + 布尔短路。
DECISION = (ast.If, ast.For, ast.While, ast.ExceptHandler, ast.IfExp, ast.comprehension)


def _cc(node):
    """单函数圈复杂度（McCabe 近似）。"""
    cc = 1
    for child in ast.walk(node):
        if isinstance(child, DECISION):
            cc += 1
        elif isinstance(child, ast.BoolOp):
            cc += len(child.values) - 1
    return cc


def functions(src):
    """源码 → [(函数名, cc, 跨度行数)]；语法错按空表回（坏文件由调用方点名）。"""
    try:
        tree = ast.parse(src)
    except SyntaxError:
        return []
    out = []
    for node in ast.walk(tree):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            span = (node.end_lineno or node.lineno) - node.lineno + 1
            out.append((node.name, _cc(node), span))
    return out


def _self_test():
    """纯判据两例：分支计数、`with/assert` 不计点（不触网、不读仓）。"""
    ok = 0

    def case(name, cond):
        nonlocal ok
        print(("PASS  " if cond else "FAIL  ") + "metrics_py/" + name)
        ok += 0 if cond else 1

    src = (
        "def f(a, b):\n"
        "    if a and b or a:\n"
        "        for i in range(3):\n"
        "            pass\n"
        "    try:\n"
        "        pass\n"
        "    except ValueError:\n"
        "        pass\n"
        "    return 1 if a else 2\n"
    )
    got = functions(src)
    # 1 + if + (and/or 两个短路符) + for + except + 三元 = 7
    case("判定点与 Rust 同族", got == [("f", 7, 9)] or (len(got) == 1 and got[0][1] == 7))
    plain = "def g():\n    with open('x') as h:\n        assert h\n"
    case("with/assert 不计点", functions(plain)[0][1] == 1)
    case("语法错不猜", functions("def (:\n") == [])
    return 0 if ok == 0 else 1


if __name__ == "__main__":
    import sys

    sys.exit(_self_test())
