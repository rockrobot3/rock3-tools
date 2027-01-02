#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""5V 轨标定表生成器（S07-B/#12）：用万用表实际电压与固件当前上报 mV 拟合
分压比，输出 rr3.rail_cal.v1 JSON；只生成候选表，真板复测与武装另行取证。

用法：
  rail-cal-gen.py --reported-mv 4100 --actual-mv 5000 [--old-div 2:1]
  rail-cal-gen.py --reported-mv 3900 4100 --actual-mv 4750 5000
  rail-cal-gen.py --self-test
"""

import argparse
import json
import sys


def rr3_ratio(old_num, old_den, reported, actual):
    if not reported or not actual or len(reported) != len(actual):
        raise ValueError("reported/actual 测量点须成对")
    if any(x <= 0 for x in reported) or any(x <= 0 for x in actual):
        raise ValueError("reported/actual mV 必须为正")
    pin_mv = [r * old_den / old_num for r in reported]
    num = sum(a * p for a, p in zip(actual, pin_mv))
    den = sum(p * p for p in pin_mv)
    return num / den


def rr3_fit(ratio, max_den=100):
    best = None
    for den in range(1, max_den + 1):
        num = max(1, round(ratio * den))
        err = abs(num / den - ratio)
        if best is None or err < best[0]:
            best = (err, num, den)
    return best[1], best[2], best[0]


def rr3_old_div(s):
    """解析旧分压比 `num:den`：须正整数对（0 分母会让换算除零崩溃）。"""
    try:
        a, b = (int(x) for x in s.split(":", 1))
    except ValueError:
        raise ValueError("--old-div 须形如 num:den 正整数")
    if a <= 0 or b <= 0:
        raise ValueError("--old-div 须正整数比")
    return a, b


def rr3_build(old_div, reported, actual, mild, severe):
    old_num, old_den = rr3_old_div(old_div)
    ratio = rr3_ratio(old_num, old_den, reported, actual)
    num, den, err = rr3_fit(ratio)
    if num > 100 or den > 100:
        raise ValueError("拟合分压比超出契约上界 100")
    if not (3000 <= severe < mild <= 6000):
        raise ValueError("阈值须满足 3000 <= severe < mild <= 6000")
    doc = {
        "schema": "rr3.rail_cal.v1",
        "divider_num": num,
        "divider_den": den,
        "mild_mv": mild,
        "severe_mv": severe,
    }
    return doc, err


def rr3_main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--reported-mv", type=int, nargs="+")
    ap.add_argument("--actual-mv", type=int, nargs="+")
    ap.add_argument("--old-div", default="2:1")
    ap.add_argument("--mild", type=int, default=4600)
    ap.add_argument("--severe", type=int, default=4400)
    ap.add_argument("--out")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        return rr3_self_test()
    if not a.reported_mv or not a.actual_mv or len(a.reported_mv) != len(a.actual_mv):
        ap.error("--reported-mv 与 --actual-mv 须成对给出")
    try:
        doc, err = rr3_build(a.old_div, a.reported_mv, a.actual_mv, a.mild, a.severe)
    except ValueError as exc:
        print(f"ERR {exc}", file=sys.stderr)
        return 2
    text = json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"
    if a.out:
        with open(a.out, "w", encoding="utf-8") as fh:
            fh.write(text)
    else:
        sys.stdout.write(text)
    print(f"INFO 拟合误差 {err:.6f}（{doc['divider_num']}:{doc['divider_den']}）", file=sys.stderr)
    return 0


def rr3_self_test():
    doc, err = rr3_build("2:1", [4000, 5000], [4500, 5625], 4600, 4400)
    assert (doc["divider_num"], doc["divider_den"]) == (9, 4), doc
    assert err < 0.02
    doc, err = rr3_build("2:1", [5000, 4000], [5000, 4000], 4600, 4400)
    assert (doc["divider_num"], doc["divider_den"]) == (2, 1), doc
    try:
        rr3_build("2:1", [4000], [5000], 4300, 4400)
    except ValueError:
        pass
    else:
        raise AssertionError("severe >= mild 应拒")
    try:
        rr3_build("0:1", [4000], [5000], 4600, 4400)
    except ValueError:
        pass
    else:
        raise AssertionError("零分母旧分压比应拒")
    print("PASS rail-cal-gen self-test")
    return 0


if __name__ == "__main__":
    sys.exit(rr3_main())
