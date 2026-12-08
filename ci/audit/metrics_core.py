# SPDX-License-Identifier: Apache-2.0
# 质量度量核（B11，规约门第 ⑫ 步）：重复率 / 圈复杂度 / 生产 panic 落点 / 函数名长度。
# 入口 = tools/ci/audit/metrics.py（CLI + 自检）；本文件只放测量口径与报告编排（扫描原语见 metrics_scan.py）。
#
# 判据与口径（真值单点在本文件，check.sh 只调它，不重复实现）：
# - 重复率：**硬门槛 3%**。相邻 W=10 条"有效行"滑窗取哈希，出现 ≥2 次的窗口
#   所覆盖行计为重复行；有效行 = 去注释、字符串/字符字面量内容折占位符、去纯
#   标点行后的非空行。生成物（文件头 @generated/自动生成）与测试面（tests/ 目录、
#   `tests.rs` 测试模块文件、cfg(test) 门 mod 块之后的尾部）不参与——它们是夹具/
#   生成数据，不是可复用缺陷。测试面判定：cfg 谓词**测试专用**（`test` 裸项/
#   `all(…test…)`），`any(…)`/`not(…)` 门是生产件不剔除（backend.rs 613 行教训）。
#   **2026-12-06 批695 起扫面含 `.py`/`.sh`**（同一张窗口表、同一个门槛）：脚本面
#   的注释与引号内容按同族纪律折掉（`metrics_scan.script_lines`），但不做语法解析；
#   CC / panic / 函数体量 / 长名四项仍是 Rust 口径，脚本面尚未有同族判据。
# - 圈复杂度：均值与单函数最大值按 `tools/ci/baseline/metrics-baseline.json` **钉基线、
#   只降不升**（与仓内红账基线门同款纪律）。目标均值 2.5，当前 2.49 已达标；
#   基线只能随重构下调，上调须在评审里说明理由。
# - 生产函数体量：单函数 >80 行计红（测试面不计——表驱动用例允许更长）；>60 与 >50
#   两档按基线只降不升，目标逐批拆到 0（即 <50 行）。阈值是本文件常量，**存量计数
#   与基线值只在 tools/ci/baseline/metrics-baseline.json**，本文不复述数值——复述
#   即漂移（曾写"存量 4"而实际已清零）。
# - 生产 panic 落点：生产面 `.unwrap()` / `.expect(` 计数（测试面按上面的同一口径
#   截除；独立成文件的 `test_support.rs` / `test_fixtures.rs` 由 `#[cfg(test)]`
#   挂载，同样不计），基线取 `unwrap_max`、**只钉不回涨**。它不是"越少越好"的
#   绝对值判据——启动期 fail-fast 与外键自证式 expect 是合理形态；这条钉的是
#   "新增 panic 必须被看见"。
# - 生产函数名：>20 字节计红；FFI 外部符号（AudioQueue*，名字由平台 ABI 决定）
#   豁免。基线取 `long_names_max`，只降不升——新代码必须 ≤20B。
# - **Python 档圈复杂度（2026-12-06 批698，独立基线）**：`.py` 全量按 `metrics_py`
#   的判定点集（与 Rust 同族：if/for/while/except/三元/推导式/布尔短路）测，
#   基线 `py_cc_mean_max` / `py_cc_max_fn` 只降不升。**不与 Rust 的 2.5/8 合并**：
#   两种语言的清单式判定（dispatch/规则表）不在一个量级，合并阈值只会逼出无意义
#   拆分。Python 侧暂不排除 test 支撑件（`*_selftest.py`/`*fixtures*`）——脚本面
#   没有 `tests/` 目录约定，先看全量，待拆分时把基线一并下调。
# - 长睡字面量（长阻塞主循环的静态半边）：只扫**模块与 rrd 守护**的生产路径
#   （`modules/rr3-*` 与 `base/runtime/services/rrd/src`，排除 bin），计
#   `sleep(Duration::from_millis|from_secs(数字))` 且 ≥1000ms 的落点，基线 0。
#   局限如实写：动态等待（`sleep(tick)`）、阻塞 IO、锁内长临界区不在本项扫面，
#   它们归评审与运行时观测；本项只钉"有人把秒级 sleep 写进主循环"这一种。
#
# 只用 Python 标准库，无外网依赖；python3 缺位时按 SKIP 纪律明说（CI runner 自带）。

import hashlib
import json
import os
import re
import subprocess
import sys

WINDOW = 10
NAME_MAX = 20
# 生产函数体量门槛：>80 行计红；测试面不参与（表驱动用例允许更长）。
FN_LINES_MAX = 80
# 下一档（只收紧不放松）：>60 行计数按基线只降不升，逐批拆到 0。
FN_TIGHT_MAX = 60
# 再下一档（目标 <50 行）：>50 行计数按基线只降不升，先清 >60 再逐批压低。
FN_NEXT_MAX = 50
FFI_PREFIXES = ("AudioQueue",)
# 独立成文件的测试夹具：由 `#[cfg(test)]` / `#[cfg(all(test, …))]` 挂载，
# `git ls-files` 会单独列出；不按文件名排除，panic/CC/重复率口径就会被测试面污染。
TEST_ONLY_FILES = ("test_support.rs", "test_fixtures.rs")
# 长睡门槛：≥1000ms 的字面量 sleep 在模块/守护生产路径上计红。
LONG_SLEEP_MS = 1000
SLEEP_LITERAL = re.compile(
    r"sleep\s*\(\s*(?:[A-Za-z_][A-Za-z0-9_]*::)*"
    r"Duration::from_(millis|secs)\s*\(\s*([0-9_]+)\s*\)"
)
# cfg(test) 门 mod 的形状：属性本体 +（可连挂的其他属性）+ mod 声明。
from metrics_py import functions as py_functions
from metrics_scan import (
    cyclomatic,
    functions,
    production_part,
    script_lines,
    significant,
    strip_code,
)

def repo_root():
    out = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"],
        capture_output=True, text=True, check=False,
    )
    if out.returncode != 0:
        print("FAIL  ⑫ 度量门在 git 仓库外运行", file=sys.stderr)
        sys.exit(1)
    return out.stdout.strip()


def rust_files(root):
    out = subprocess.run(
        ["git", "ls-files", "*.rs"],
        cwd=root, capture_output=True, text=True, check=True,
    )
    return [f for f in out.stdout.splitlines() if f]


def script_files(root):
    """脚本面（.py/.sh）：只进**重复率**扫面（批695）。

    CC / panic / 函数体量 / 长名四项是 Rust 口径（语法级），脚本面尚未有同族判据；
    把文本级重复率先扩过来，是因为它不依赖语言解析、成本为零，而拷贝粘贴在脚本面
    同样是真缺陷。CC 面的普查读数见 check.sh ⑫ 的文档与计划册批695 条目。
    """
    out = subprocess.run(
        ["git", "ls-files", "*.py", "*.sh"],
        cwd=root, capture_output=True, text=True, check=True,
    )
    return [f for f in out.stdout.splitlines() if f]


def _src_of(root, rel):
    """读一份生产源并去注释；生成物返回 None（读取失败按门禁口径直接退出）。"""
    path = os.path.join(root, rel)
    try:
        raw = open(path, encoding="utf-8", errors="ignore").read()
    except OSError as e:
        print(f"FAIL  ⑫ 读取失败 {rel}: {e}", file=sys.stderr)
        sys.exit(1)
    head = "\n".join(raw.splitlines()[:5])
    if "@generated" in head or "自动生成" in raw[:400]:
        return None
    return production_part(strip_code(raw))


def _scan_file(rel, src):
    """单文件生产面：panic 落点 / 长睡 / 函数指标 / 有效行。

    `unwrap_locs` 是 `(rel, 行号)` 清单：production_part 以等量换行摘测试块，
    行号即原文行号（批453）——回涨时能直接点到现场，不用人工搜。
    """
    unwrap_locs = [
        (rel, src.count("\n", 0, m.start()) + 1)
        for m in re.finditer(r"\.unwrap\(\)|\.expect\(", src)
    ]
    long_sleeps = _long_sleeps(rel, src)
    ccs, long_names = [], []
    over, over60, over50 = [], [], []
    for name, body in functions(src):
        ccs.append(cyclomatic(body))
        n = len(body.splitlines())
        if n > FN_LINES_MAX:
            over.append((rel, name, n))
        if n > FN_TIGHT_MAX:
            over60.append((rel, name, n))
        if n > FN_NEXT_MAX:
            over50.append((rel, name, n))
        if len(name.encode()) > NAME_MAX and not name.startswith(FFI_PREFIXES):
            long_names.append(name)
    lines = significant(src.splitlines())
    return unwrap_locs, long_sleeps, ccs, long_names, over, over60, over50, lines


def _dup_hits(dup_occ):
    """重复窗口命中的行坐标集合（同一窗口出现多次即全记）。"""
    dup = set()
    for occ in dup_occ.values():
        if len(occ) > 1:
            for rel, i in occ:
                for k in range(WINDOW):
                    dup.add((rel, i + k))
    return dup


def measure(root):
    dup_occ = {}
    total_lines = 0
    ccs, long_names = [], []
    unwrap_sites = 0
    unwrap_locs = []
    long_sleeps = []
    fn_over, fn_over60, fn_over50 = [], [], []
    for rel in rust_files(root):
        base_name = os.path.basename(rel)
        if ("/tests/" in rel or rel.startswith("tests/")
                or base_name == "tests.rs" or base_name in TEST_ONLY_FILES):
            continue
        src = _src_of(root, rel)
        if src is None:
            continue
        (u, sleeps, f_ccs, names, over, over60, over50, lines) = _scan_file(rel, src)
        unwrap_sites += len(u)
        unwrap_locs.extend(u)
        long_sleeps.extend(sleeps)
        ccs.extend(f_ccs)
        long_names.extend(names)
        fn_over.extend(over)
        fn_over60.extend(over60)
        fn_over50.extend(over50)
        total_lines += len(lines)
        for i in range(len(lines) - WINDOW + 1):
            h = hashlib.md5("\n".join(lines[i : i + WINDOW]).encode()).hexdigest()
            dup_occ.setdefault(h, []).append((rel, i))
    # 脚本面只进重复率（批695）：同一张窗口表、同一个门槛，不另立第二套判据。
    for rel in script_files(root):
        try:
            raw = open(os.path.join(root, rel), encoding="utf-8", errors="ignore").read()
        except OSError as e:
            print(f"FAIL  ⑫ 读取失败 {rel}: {e}", file=sys.stderr)
            sys.exit(1)
        lines = script_lines(raw)
        total_lines += len(lines)
        for i in range(len(lines) - WINDOW + 1):
            h = hashlib.md5("\n".join(lines[i : i + WINDOW]).encode()).hexdigest()
            dup_occ.setdefault(h, []).append((rel, i))
    return (
        total_lines, len(_dup_hits(dup_occ)), ccs, long_names, unwrap_sites,
        unwrap_locs, long_sleeps, fn_over, fn_over60, fn_over50,
    )


def measure_py(root):
    """Python 侧圈复杂度（批698）：[(相对路径, 函数名, cc)]。

    与 Rust 档**各算各的**：判定点集同族（见 `metrics_py` 头注），但基线独立——
    两种语言的清单式判定不在一个量级，合并阈值只会逼出无意义的拆分。
    """
    rows = []
    for rel in script_files(root):
        if not rel.endswith(".py"):
            continue
        try:
            src = open(os.path.join(root, rel), encoding="utf-8", errors="ignore").read()
        except OSError as e:
            print(f"FAIL  ⑫ 读取失败 {rel}: {e}", file=sys.stderr)
            sys.exit(1)
        for name, cc, _span in py_functions(src):
            rows.append((rel, name, cc))
    return rows


def _sleep_scope(rel):
    """长睡扫面：模块生产码与 rrd 守护主循环；bin 夹具/测试面不在内。

    扫面边界即工程裁定（2026-11-24 明示）：下列秒级等待属板侧启动/看门狗
    窗口或仿真常驻，不进主循环语义，故不扫：
    - tools/firmware/esp32-periph-base/src/boot.rs（1s 上电稳、30s 配网窗口）
    - tools/firmware/esp32-periph-base/src/httpd/serve/start.rs（1s 监听重试退避）
    - tools/firmware/espidf-sentinel/src/main.rs（30s 哨兵巡检周期）
    - base/runtime/services/rrd/src/bin/sim_peer.rs（仿真常驻心跳）
    """
    if rel.startswith("modules/rr3-"):
        return True
    return rel.startswith("base/runtime/services/rrd/src/") and "/bin/" not in rel


def _long_sleeps(rel, src):
    """该文件生产面的长睡落点（≥[`LONG_SLEEP_MS`] 的字面量）。"""
    if not _sleep_scope(rel):
        return []
    out = []
    for m in SLEEP_LITERAL.finditer(src):
        unit, raw = m.group(1), int(m.group(2).replace("_", ""))
        ms = raw if unit == "millis" else raw * 1000
        if ms >= LONG_SLEEP_MS:
            out.append((rel, ms))
    return out


def load_baseline(root):
    path = os.path.join(root, "tools", "ci", "baseline", "metrics-baseline.json")
    with open(path, encoding="utf-8") as f:
        return json.load(f)
