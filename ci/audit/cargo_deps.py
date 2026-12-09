#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""⑨-w 依赖面判据的 TOML 解析核（2026-11-30 批435 根因修复）。

为什么：9w 原判据用 `名 =` 形状的行匹配，只认内联键形式；TOML 里等价写法
`[dependencies.rr-hal]`、`dependencies.rr-hal = ...`、`[target.'cfg(...)'.dependencies.rr-hal]`
一律漏判——批435 负例实测：给板侧清单追加 `[dependencies.rr-hal]` 段后
`rr3_step_9w` 仍判 PASS（假绿）。本核按 TOML 语义收集所有依赖表（含
dev/build/target 专属）的键名，下面三条判据因此不再有形式旁路。

判据（与 steps/9w.sh 同文）：
  ① 板侧 `rock3-tools/firmware/esp32-periph-base/Cargo.toml` 不得依赖实现 crate
     `rr-hal` / `rr-bus` / `rrd`（architecture §14）；
  ② 单元 `rock3-modules/*/Cargo.toml` 必须直依 `rr-hal-api`（契约符号不走实现 crate re-export）；
  ③ 单元必须直依 `rr-bus-api` 且不得列 `rr-bus`（基-35 窄化②）。

退出码：0 = 全部通过；1 = 违例；2 = 取数/解析失败或枚举打空（fail-closed）。
"""

import sys
import tomllib
from pathlib import Path

BANNED_BOARD = {"rr-hal", "rr-bus", "rrd"}
UNIT_MANIFESTS = "rock3-modules/*/Cargo.toml"
BOARD_MANIFEST = "rock3-tools/firmware/esp32-periph-base/Cargo.toml"
DEP_TABLES = {"dependencies", "dev-dependencies", "build-dependencies"}


def dep_names(doc):
    """收集 manifest 里所有依赖表的键名（含 target 专属表与嵌套表形式）。"""
    names = set()

    def walk(table):
        for key, value in table.items():
            if key in DEP_TABLES and isinstance(value, dict):
                names.update(value.keys())
            elif key == "target" and isinstance(value, dict):
                for sub in value.values():
                    if isinstance(sub, dict):
                        walk(sub)

    walk(doc)
    return names


def check_board(root):
    path = root / BOARD_MANIFEST
    with open(path, "rb") as f:
        names = dep_names(tomllib.load(f))
    bad = sorted(names & BANNED_BOARD)
    if bad:
        return [f"FAIL  ⑨-w 板侧 Cargo 出现实现 crate 依赖（{', '.join(bad)}）"]
    return [f"PASS  ⑨-w 板侧零实现 crate 依赖（{BOARD_MANIFEST}，rr-hal/rr-bus/rrd 三件钉住）"]


def check_units(root):
    # 单元 = 带 src/main.rs 的可部署 crate；rock3-modules/ 下的共享库叶（rr3-sdk）只有
    # src/lib.rs，不是单元，其依赖面由本叶 ci/check.sh 判。
    files = sorted(p for p in root.glob(UNIT_MANIFESTS)
                   if (p.parent / "src" / "main.rs").is_file())
    if not files:
        return ["FAIL  ⑨-w 单元 Cargo.toml 枚举打空（门禁失效，不放行）"], True, 0
    lines, bad = [], False
    for path in files:
        rel = path.relative_to(root).as_posix()
        with open(path, "rb") as f:
            names = dep_names(tomllib.load(f))
        miss_hal = "rr-hal-api" not in names
        bus_ok = "rr-bus-api" in names and "rr-bus" not in names
        if miss_hal:
            lines.append(f"FAIL  ⑨-w {rel} 未声明 rr-hal-api（契约符号须直依能力面 crate）")
            bad = True
        if not bus_ok:
            lines.append(f"FAIL  ⑨-w {rel} 承载面依赖违例（须直依 rr-bus-api 且不得列 rr-bus）")
            bad = True
        if not miss_hal and bus_ok:
            lines.append(f"PASS  ⑨-w {rel} 依赖面合规（rr-hal-api + rr-bus-api，无 rr-bus）")
    return lines, bad, len(files)


def self_test():
    """四例：段形式/点键/内联键三种写法都识别；target 专属表也识别。"""
    cases = [
        ("内联键", {"dependencies": {"rr-hal": "1"}}, {"rr-hal"}),
        ("段形式", {"dependencies": {"rr-hal": {"path": "x"}}}, {"rr-hal"}),
        (
            "target 专属",
            {"target": {"cfg(unix)": {"dependencies": {"rrd": {"path": "x"}}}}},
            {"rrd"},
        ),
        ("干净清单", {"dependencies": {"rr-hal-api": "1"}}, {"rr-hal-api"}),
    ]
    ok = True
    for name, doc, want in cases:
        got = dep_names(doc)
        passed = got == want
        ok = ok and passed
        print(("PASS  " if passed else "FAIL  ") + "依赖面解析自检：" + name)
    return 0 if ok else 1


def main(argv):
    if "--self-test" in argv[1:]:
        return self_test()
    root = Path(__file__).resolve().parents[3]
    try:
        lines = check_board(root)
        unit_lines, bad, count = check_units(root)
    except (OSError, tomllib.TOMLDecodeError) as e:
        print(f"FAIL  ⑨-w 依赖面解析失败（fail-closed）: {e}", file=sys.stderr)
        return 2
    fail = any(line.startswith("FAIL") for line in lines)
    for line in lines + unit_lines:
        print(line)
    if fail or bad:
        return 1
    print(
        f"PASS  ⑨-w 依赖键 TOML 形态核：{count} 单元 + 板侧全合规"
        "（段形式/点键/target 专属全覆盖）"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
