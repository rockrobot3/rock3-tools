# SPDX-License-Identifier: Apache-2.0
"""DoA 探针判据自检（批1054）：judge 映射 / 验收输出快照 / 无效轮计分。

独立成件（doa_probe.py 守 400 行管理档）。起因：批916 拆 probe_tty 时丢过
`import sys`，十支探针 import 即崩 NameError，板上 A 轨挂起未暴露（⑥b/⑫
静态度量均不拦运行期名字错）——本件把"探针判据面可导入且输出形态钉死"
接进 ⑲ 周期执法，拆件损伤不再静默。

判据面（不触板、不触串口，line 打桩）：映射零点（MIRROR/BIAS/死区边界）、
验收打印快照（golden 逐字形态）、计分表（total/valid/ok）。"""

import io
import os
import sys
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import doa_probe

#: golden 快照关键行（fixture 与 _fixture_rows 一致；改输出形态须同批改这里）。
_GOLDEN = (
    "=== 3×N 验收（xcorr 镜像映射；偏置 0.000、中位死区 ±0.70；每侧 ≥8/10 通过）===",
    "T1 L  （无触发/作废）",
    "T2 L   frac= -2.10 adj= -2.10 c=0.200 判=L ✓",
    "T3 L   frac= +1.30 adj= +1.30 c=0.300 判=R ✗",
    "T4 L   frac= -0.50 adj= -0.50 c=0.100 判=C ✗",
    "T5 L   frac= -3.40 c=0.050（主峰置信不足，记无效）",
    "  左: 6/10 正确（有效 8/10）FAIL",
    "  中: 2/2 正确（有效 2/2）FAIL",
    "  右: 2/2 正确（有效 2/2）FAIL",
    "[FAIL] L/C/R×10 DoA 验收（镜像映射=是）",
    "解析失败 3 次",
)


def _fixture_rows():
    """覆盖全部计分形态：无触发/判对/判错/死区/低置信（L×10 + C/R 少量）。"""
    l_rows = [
        ("L", None, None, None, None, 0.0),
        ("L", 1, 1, 1, -2.10, 0.20),
        ("L", 1, 1, 1, +1.30, 0.30),
        ("L", 1, 1, 1, -0.50, 0.10),
        ("L", 1, 1, 1, -3.40, 0.05),
        ("L", 1, 1, 1, -2.20, 0.40),
        ("L", 1, 1, 1, -1.80, 0.15),
        ("L", 1, 1, 1, -1.10, 0.20),
        ("L", 1, 1, 1, -2.00, 0.25),
        ("L", 1, 1, 1, -1.50, 0.10),
    ]
    return l_rows + [
        ("C", 1, 1, 1, -0.10, 0.20), ("C", 1, 1, 1, +0.30, 0.20),
        ("R", 1, 1, 1, +2.20, 0.20), ("R", 1, 1, 1, +1.80, 0.20),
    ]


def _acc_output():
    """喂 fixture 抓 report_acc 输出：line 打桩（判据不涉串口面）、stdout 捕获。"""
    doa_probe.TRIALS = 10
    doa_probe.ACC_SIDES = ["L", "C", "R"]
    doa_probe.BIAS = 0.0
    doa_probe.CENTER_BAND = 0.7
    doa_probe.MIRROR = True
    doa_probe.parse_errors = 3
    doa_probe.line = lambda fd, cmd, wait=0.8: b""
    buf = io.StringIO()
    with redirect_stdout(buf):
        doa_probe.report_acc(0, _fixture_rows())
    return buf.getvalue()


def _cases():
    cases = []
    doa_probe.BIAS, doa_probe.CENTER_BAND, doa_probe.MIRROR = 0.0, 0.7, True
    for frac, want in ((-2.0, "L"), (+2.0, "R"), (-0.5, "C"), (+0.7, "C"),
                       (+0.8, "R"), (-0.7001, "L")):
        cases.append((f"judge 镜像 frac={frac:+.4f}→{want}",
                      doa_probe.rr3_judge_xc(frac) == want))
    doa_probe.MIRROR = False
    for frac, want in ((+2.0, "L"), (-2.0, "R")):
        cases.append((f"judge 直读 frac={frac:+.1f}→{want}",
                      doa_probe.rr3_judge_xc(frac) == want))
    doa_probe.BIAS = 0.5
    cases.append(("judge 偏置修正 frac=0.5→C", doa_probe.rr3_judge_xc(0.5) == "C"))
    doa_probe.BIAS, doa_probe.MIRROR = 0.0, True

    out = _acc_output()
    for want in _GOLDEN:
        cases.append((f"验收快照含「{want[:18]}…」", want in out))
    stat = {"L": {"total": 0, "valid": 0, "ok": 0},
            "C": {"total": 0, "valid": 0, "ok": 0},
            "R": {"total": 0, "valid": 0, "ok": 0}}
    doa_probe._acc_trial_lines(_fixture_rows(), stat)
    l = stat["L"]
    cases.append((f"计分 L total/valid/ok={l['total']}/{l['valid']}/{l['ok']}",
                  (l["total"], l["valid"], l["ok"]) == (10, 8, 6)))
    return cases


def main():
    ok = 0
    for name, good in _cases():
        print(("PASS  " if good else "FAIL  ") + "doa_probe/" + name)
        ok += 0 if good else 1
    return 0 if ok == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
