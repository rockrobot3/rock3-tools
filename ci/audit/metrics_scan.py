# SPDX-License-Identifier: Apache-2.0
"""质量度量的词法扫描面（2026-12-02 批583 自 metrics_core.py 按职责下沉）。

只做"把 Rust 源拆成可度量单元"：剥注释与字符串字面量、识别测试面并截除、
抽取函数体与有效行。门槛与报告编排住 metrics_core.py，本文件不判断任何阈值。
"""

import re

TEST_ATTR = re.compile(r"#\[cfg\(")
TEST_MOD_TAIL = re.compile(
    r"\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\b"
)
TEST_ITEM_TAIL = re.compile(
    r"\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:(?:pub|pub\(crate\)|pub\(super\))\s+)?"
    r"(mod|fn|const|static|use|type)\b"
)


def _pred_test_only(src, open_paren):
    """cfg 谓词是否**测试专用**：`test` 裸项或 `all(…test…)` 算；
    `any(…)`/`not(…)` 不算——`#[cfg(any(target_os = "linux", test))]` 是
    linux 生产件（树莓派档必需），误判会把整段生产代码藏出度量
    （实测 rr-hal/backend.rs 613 行）。"""
    depth, k = 1, open_paren + 1
    while k < len(src) and depth:
        if src[k] == "(":
            depth += 1
        elif src[k] == ")":
            depth -= 1
        k += 1
    pred = src[open_paren + 1 : k - 1]
    head = pred.lstrip()
    if head.startswith("any(") or head.startswith("not("):
        return False
    return re.search(r"\btest\b", pred) is not None


def _item_end(src, head_at):
    """项体终点（含）：`{…}` 平衡配对，或语句形到 `;`；找不到按体处理。"""
    body_at = src.find("{", head_at)
    semi_at = src.find(";", head_at)
    if body_at < 0 or (0 <= semi_at < body_at):
        return semi_at + 1
    depth, k = 0, body_at
    while k < len(src):
        if src[k] == "{":
            depth += 1
        elif src[k] == "}":
            depth -= 1
            if depth == 0:
                return k + 1
        k += 1
    return len(src)


def production_part(src):
    """截掉测试面：**测试专用 cfg 门**（`test` 裸项/`all(…test…)`）的 mod 块
    整体摘除、单项（fn/const/use/…）就地剔除，其余文本原样保留。

    只认"cfg(test) 属性（可连挂其他属性）+ 项"形状；逐项门是散点测试辅助，
    只摘项不伤其后生产（`fn main` 必须留在度量内，实测 rr3-audio-rec main
    CC 46 曾被整段藏出）。测试 mod 亦只摘块、不截尾——生产项可以排在测试
    模块之后（httpd.rs 实证），位置不是判据。入参须是 strip_code 之后的
    文本：注释/字符串里提到 `#[cfg(test)]` 不构成依据。
    摘除的块/项用**等量换行**占位：生产面行号与原文一一对应，panic 落点
    才能回指 `file:line`（批453；空行不进有效行与重复窗口，度量不变）。"""
    pos = 0
    while True:
        m = TEST_ATTR.search(src, pos)
        if not m:
            return src
        if not _pred_test_only(src, m.end() - 1):
            pos = m.end()
            continue
        im = TEST_ITEM_TAIL.match(src[m.start() :])
        if not im:
            pos = m.end()
            continue
        if im.group(1) == "mod":
            # 测试专用 mod：只摘掉这个 mod 块，不截断其后文本——此前按"mod 之后
            # 整段是测试尾巴"直接截尾，实测把 httpd.rs 测试模块之后的生产段
            # （线程起子与白名单 CString 自证）整段藏出度量，拆分搬文件后才暴露。
            # 语法上生产项完全可以排在测试模块之后，度量不得以位置代替判据。
            end = _item_end(src, m.start() + im.end(1))
            src = src[: m.start()] + "\n" * src.count("\n", m.start(), end) + src[end:]
            pos = m.start()
            continue
        end = _item_end(src, m.start() + im.end(1))
        src = src[: m.start()] + "\n" * src.count("\n", m.start(), end) + src[end:]
        pos = m.start()



def _raw_string_at(src, i):
    """`i` 处是否生字符串前缀（r"…" / r#"…"#，b/br 前缀同理）。
    返回 (引号下标, 井号数)；否则 None。识别失败按普通字符处理。"""
    j = i
    if j < len(src) and src[j] == "b":
        j += 1
    if j >= len(src) or src[j] != "r":
        return None
    j += 1
    hashes = 0
    while j < len(src) and src[j] == "#":
        hashes += 1
        j += 1
    if j >= len(src) or src[j] != '"':
        return None
    return j, hashes


def _skip_line_comment(src, i, n):
    """`//` 行注释：跳到行尾换行（保留换行本身）。"""
    j = src.find("\n", i)
    return n if j < 0 else j


def _skip_block_comment(src, i, n, out):
    """`/* */` 块注释：内容折成等量换行（行结构不丢）。"""
    j = src.find("*/", i + 2)
    end = n if j < 0 else j + 2
    out.append("\n" * src.count("\n", i, end))
    return end


def _skip_string(src, i, n, out):
    """字符串字面量（含 `r#"..."#` 生字符串）：内容折 `""`，换行照留。"""
    if src[i] == '"':
        out.append('""')
        j, term = i + 1, None
    else:
        q, hashes = _raw_string_at(src, i)
        out.append('""')
        j, term = q + 1, '"' + "#" * hashes
    while j < n:
        if term is None and src[j] == "\\":
            j += 2
        elif term is not None and src.startswith(term, j):
            j += len(term)
            break
        elif term is None and src[j] == '"':
            j += 1
            break
        else:
            if src[j] == "\n":
                out.append("\n")
            j += 1
    return j


def _skip_char(src, i, n, out):
    """字符/字节字面量（`'x'` / `'\\…'`）：折 `''`，换行照留。"""
    out.append("''")
    j = i + 1
    while j < n:
        if src[j] == "\\":
            j += 2
        elif src[j] == "'":
            j += 1
            break
        else:
            if src[j] == "\n":
                out.append("\n")
            j += 1
    return j


def strip_code(src):
    """去注释；字符串/字符字面量/生字符串内容折占位符，保留换行与代码行结构。

    字符字面量与生命周期用"引号后形制"消歧：`'x'`/`'\\''` 是字面量（折
    `''`），`'a`/`'static`/`'label:` 是生命周期（单引号直通）——不消歧则
    `.strip_prefix('"')` 这类内嵌双引号的字面量会让字符串态翻转级联，整段
    生产代码被当字符串内容吞掉（实测 evidence.rs 测试 mod 因此漏截断）。
    生字符串终止符是 `"` + 等量 `#`，不认转义。"""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            i = _skip_line_comment(src, i, n)
        elif c == "/" and i + 1 < n and src[i + 1] == "*":
            i = _skip_block_comment(src, i, n, out)
        elif c == '"' or _raw_string_at(src, i):
            i = _skip_string(src, i, n, out)
        elif c == "'" and (i + 2 < n and src[i + 2] == "'" or i + 1 < n and src[i + 1] == "\\"):
            i = _skip_char(src, i, n, out)
        else:
            out.append(c)
            i += 1
    return "".join(out)


def functions(src):
    """(名字, 函数体) 列表；花括号配对取体，声明无体（trait 方法）跳过。

    签名扫描按圆括号/方括号深度判定：`-> [u8; 32]` / `x: [u8; N]` 里的分号
    属于类型而非声明终止，只有深度 0 的分号才是无体声明（2026-11-23 修：
    旧写法把整类数组返回/参数函数漏出度量面）。"""
    out = []
    for m in re.finditer(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)", src):
        depth = 0
        body_at = -1
        k = m.end()
        while k < len(src):
            c = src[k]
            if c in "([":
                depth += 1
            elif c in ")]":
                depth = max(0, depth - 1)
            elif c == "{" and depth == 0:
                body_at = k
                break
            elif c == ";" and depth == 0:
                break
            k += 1
        if body_at < 0:
            continue
        depth, k = 0, body_at
        while k < len(src):
            if src[k] == "{":
                depth += 1
            elif src[k] == "}":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        out.append((m.group(1), src[body_at + 1 : k]))
    return out


def _bool_or(body):
    """布尔短路 `||` 计数：排除零参闭包（`|| ...` / `move || ...` / `async || ...`）。

    Rust 里 `||` 有两种词法：布尔或与零参闭包。旧写法把闭包也算判定点，
    全仓 232 处假点（2026-11-23 修）——闭包不是分支，不进 McCabe。"""
    hits = 0
    for m in re.finditer(r"\|\|", body):
        if re.search(r"\b(?:move|async)\s*$", body[: m.start()]):
            continue
        i = m.start() - 1
        while i >= 0 and body[i] in " \t\n":
            i -= 1
        if i >= 0 and body[i] not in "([,=;{}>:":
            hits += 1
    return hits


def cyclomatic(body):
    """McCabe 近似：1 + 判定点（if/for/while/loop/匹配臂/布尔短路/?）。"""
    points = 0
    for pat in (r"\bif\b", r"\bfor\b", r"\bwhile\b", r"\bloop\b", r"=>", r"&&", r"\?"):
        points += len(re.findall(pat, body))
    points += _bool_or(body)
    return 1 + points


def significant(lines):
    """有效行：去空白归一，剔掉纯标点行（}、}); 等不构成克隆证据）。"""
    keep = []
    for raw in lines:
        line = re.sub(r"\s+", " ", raw).strip()
        if not line:
            continue
        core = re.sub(r"[\s{}()\[\];,]+", "", line)
        if len(core) < 4:
            continue
        keep.append(line)
    return keep




def script_lines(src):
    """脚本面（.py/.sh）的有效行：去整行注释、折引号内容，再走同一 `significant`。

    Rust 的 `strip_code` 认 `//` 与生字符串；脚本面的注释是 `#`、引号是 '…'/\"…\"。
    本函数只做重复率需要的两件事——**注释与字面量内容不构成克隆证据**——不追
    语法树：重复率是文本级判据，过度精确反而会把同形结构判成不同。

    `#` 只在行首或空白后才算注释：`${x#y}`、`printf '#…'` 这类内嵌宁可少剥，
    不可误剥（误剥会把代码行截成残句，凭空造出"相同片段"）。
    """
    out = []
    for raw in src.splitlines():
        line = re.sub(r"(^|\s)#.*$", "", raw)
        line = re.sub(r'"[^"]*"', '""', line)
        line = re.sub(r"'[^']*'", "''", line)
        if line.strip():
            out.append(line)
    return significant(out)
