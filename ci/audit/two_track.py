#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""两轨启动参数对表（批498）：出厂轨 S99rrd 与发行版轨 rrd.service 必须同源。

为什么需要：批469–476 把两轨的启动面（三参数 `--socket/--contracts/--profile`、
`RR3_REBOOT_OK=1`、amixer 电平预置）逐项对平，但**对表是一次性人工动作**——
只改一边时流水线不会红（buildroot 断言只核 S99rrd 自己的接线串，unit 侧无人对账）。
"两轨注入约定同源"是 ADR-0013 的纪律，本判据把它变成每拍机判。

只解析两侧文本，不执行、不构建：
- unit 侧取 `ExecStart=` 的三参数串（一行）；
- 出厂侧取 S99rrd heredoc 里的 rrd 调用（跨行，先用续行符拼接）；
- 另判两处 `RR3_REBOOT_OK=1` 与 `amixer -c Device sset PCM 100%`；
- 板级 drop-in（`boards/*/etc/systemd/system/rrd.service.d/*.conf`）**不得重定义
  启动面**（批506）：drop-in 改 `ExecStart` 时 unit 文本不变，两轨对表会照旧判绿，
  而板上真正跑的命令已经换掉——这是"对表同源"覆盖不到的盲区；
- `--profile` 的装机名必须在仓内有源（`rock3-profiles/<kind>/<名>.toml`，ADR-0034；批507）：两轨可以"同源但
  都错"（同一个拼写错误），同源判据抓不到目标缺失。

退出码：0 = 同源；1 = 有不同源项（逐条点名）；2 = 取数失败/用法错。
"""

import re
import sys
import tempfile
from pathlib import Path

UNIT = Path("rock3-base/os/distro/units/rrd.service")
S99 = Path("rock3-base/os/buildroot/board/radxa-zero3/post-build.sh")
TRIO = re.compile(r"--socket\s+([^\s;]+)\s+--contracts\s+([^\s;]+)\s+--profile\s+([^\s;]+)")
AMIXER = "amixer -c Device sset PCM 100%"
REBOOT = "RR3_REBOOT_OK=1"
DROP_GLOB = "rock3-base/os/distro/boards/*/etc/systemd/system/rrd.service.d/*.conf"
OVERRIDE = ("ExecStart=", "ExecStartPre=", "ExecStartPost=")


def _joined(text):
    """续行符拼接：shell 多行命令先并成一行再匹配（`\\\\\\n` → 空格）。"""
    return text.replace("\\\n", " ")


def params_of_service(text):
    """unit 文本 → 三参数元组（找不到返回 None）。"""
    m = TRIO.search(_joined(text))
    return m.groups() if m else None


def params_of_s99(text):
    """post-build.sh 文本 → S99rrd 的三参数元组（找不到返回 None）。"""
    m = TRIO.search(_joined(text))
    return m.groups() if m else None


def problems(unit_text, s99_text):
    """两轨对表：三参数逐一判等，外加两个启动标志。"""
    bad = []
    up, sp = params_of_service(unit_text), params_of_s99(s99_text)
    if up is None:
        bad.append(f"{UNIT} 解析不到 --socket/--contracts/--profile 三参数")
    if sp is None:
        bad.append(f"{S99} 解析不到 S99rrd 的 --socket/--contracts/--profile 三参数")
    if up and sp and up != sp:
        for name, a, b in zip(("--socket", "--contracts", "--profile"), up, sp):
            if a != b:
                bad.append(f"两轨启动参数不同源：{name} unit={a} 出厂={b}")
    for label, text in ((str(UNIT), unit_text), (str(S99), s99_text)):
        if REBOOT not in _joined(text):
            bad.append(f"{label} 缺 {REBOOT}（重启执行面两轨不同源）")
        if AMIXER not in _joined(text):
            bad.append(f"{label} 缺 amixer 预置（{AMIXER}）")
    return bad


def _load(root):
    return ((root / UNIT).read_text(encoding="utf-8"),
            (root / S99).read_text(encoding="utf-8"))


def dropin_problems(root):
    """板级 drop-in 重定义启动面 → 对表失效（unit 文本没变，跑的命令变了）。"""
    bad = []
    for p in sorted(root.glob(DROP_GLOB)):
        for no, line in enumerate(p.read_text(encoding="utf-8").splitlines(), 1):
            s = line.strip()
            if not s or s.startswith("#") or not s.startswith(OVERRIDE):
                continue
            key = s.split("=", 1)[0]
            bad.append(f"{p.relative_to(root)}:{no} drop-in 重定义 {key}=（unit 文本不变，"
                       f"两轨对表失效；改启动面须同批评审）")
    return bad


def target_problems(unit_text, root):
    """同源不等于正确：装机后的 `--profile` 目标必须在仓内有源（批507）。

    ADR-0034 起装配单分四类落 `rock3-profiles/<kind>/<名>.toml`，装机路径与仓内相对布局
    同形；兼容平铺 `rock3-profiles/<名>.toml`（历史装机/夹具）。
    """
    trio = params_of_service(unit_text)
    if trio is None:
        return []  # 解析失败由 problems() 点名，这里不重复报
    target = trio[2]
    tail = target.split("/profiles/", 1)
    rels = []
    if len(tail) == 2:
        rels.append("rock3-profiles/" + tail[1])
    rels.append("rock3-profiles/" + Path(target).name)
    for rel in rels:
        if (root / rel).is_file():
            return []
    return [f"--profile 指向 {target}，但仓内 {rels[0]} 不存在"
            f"（两轨同源 ≠ 两轨都对：改装配单名须同步建文件；ADR-0034 分四类落位）"]


def _unit_fixture():
    return ("[Service]\nEnvironment=RR3_REBOOT_OK=1\n"
            f"ExecStartPre=-/usr/bin/{AMIXER}\n"
            "ExecStart=/usr/bin/rrd --socket /var/run/rock3-ipc.sock "
            "--contracts /usr/lib/rockrobot3/contracts "
            "--profile /usr/lib/rockrobot3/profiles/variants/distro.toml\n")


def _s99_fixture():
    return ("\t\tif ! start-stop-daemon -S -b -m -p /var/run/rrd.pid \\\n"
            "\t\t-x /usr/bin/rrd-supervise -- /usr/bin/rrd --socket /var/run/rock3-ipc.sock \\\n"
            "\t\t--contracts /usr/lib/rockrobot3/contracts \\\n"
            "\t\t--profile /usr/lib/rockrobot3/profiles/variants/distro.toml; then\n"
            "\t\t\texport RR3_REBOOT_OK=1\n"
            f"\t\t\t{AMIXER} >/dev/null 2>&1\n")


def self_test():
    """四例：同源零误报；只改一侧被抓；drop-in 覆盖被抓；装配单缺件被抓。"""
    unit, s99 = _unit_fixture(), _s99_fixture()
    ok = not problems(unit, s99)
    bad = problems(unit, s99.replace(
        "profiles/variants/distro.toml", "profiles/reference/default.toml"))
    hit = any("--profile" in b for b in bad)
    print(("PASS  " if ok else "FAIL  ") + "self-test/两轨同源夹具零误报")
    print(("PASS  " if hit else "FAIL  ") + "self-test/只改出厂侧 profile 被抓")
    caught = _dropin_fixture()
    print(("PASS  " if caught else "FAIL  ") + "self-test/drop-in 重定义 ExecStart 被抓")
    target = _target_fixture()
    print(("PASS  " if target else "FAIL  ") + "self-test/装配单缺件被抓")
    return 0 if (ok and hit and caught and target) else 1


def _dropin_fixture():
    """临时根造一份重定义 ExecStart 的 drop-in，判它被抓（不触真仓）。"""
    with tempfile.TemporaryDirectory() as td:
        d = Path(td) / "rock3-base/os/distro/boards/x/etc/systemd/system/rrd.service.d"
        d.mkdir(parents=True)
        (d / "x.conf").write_text("[Service]\nExecStart=/usr/bin/rrd --socket /tmp/s\n",
                                  encoding="utf-8")
        return any("ExecStart=" in b for b in dropin_problems(Path(td)))


def _target_fixture():
    """临时根：装配单在场零误报；删掉后点名（同源≠都对）。"""
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        (root / "rock3-profiles/variants").mkdir(parents=True)
        f = root / "rock3-profiles" / "variants" / "distro.toml"
        f.write_text("", encoding="utf-8")
        ok = not target_problems(_unit_fixture(), root)
        f.unlink()
        hit = any("rock3-profiles/variants/distro.toml" in b
                  for b in target_problems(_unit_fixture(), root))
        return ok and hit


def main():
    if len(sys.argv) == 2 and sys.argv[1] == "--self-test":
        return self_test()
    root = Path(".")
    if len(sys.argv) == 3 and sys.argv[1] == "--root":
        root = Path(sys.argv[2])
    try:
        unit_text, s99_text = _load(root)
    except OSError as e:
        print(f"FAIL  两轨启动参数对表无法取数（{e}）", file=sys.stderr)
        return 2
    bad = problems(unit_text, s99_text) + dropin_problems(root) + target_problems(unit_text, root)
    for b in bad:
        print("FAIL  " + b)
    if bad:
        print(f"FAIL  两轨启动面对表失败 {len(bad)} 处（不同源 / drop-in 覆盖 / 目标缺失）")
        return 1
    print("PASS  两轨启动参数同源（--socket/--contracts/--profile ＋ RR3_REBOOT_OK ＋ amixer；"
          "drop-in 无启动面重定义；--profile 目标在仓内存在）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
