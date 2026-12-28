#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""串口控制台采集器：显式释放 DTR/RTS 后收原始字节（macOS/Linux 通用）。

现场教训（W7 控制台根修）：`cat` 或裸 `stty` 打开 CH340 时 DTR/RTS 常停在
置位态，EN/GPIO0 被拉低，实测表现为"ROM 日志可读、随后全是噪声"，极易误判
成固件控制台配错（真板复核：本工具下同一固件日志 100% 可读）。故本工具先
清两线再收流，收尾用可打印率自检并对低可打印率给出排查指向。

用法：
  python3 rock3-tools/deploy/console-log.py                 # 自动探测口，115200，直到 Ctrl-C
  python3 rock3-tools/deploy/console-log.py -s 15 -o /tmp/board.log
"""

import argparse
import fcntl
import glob
import math
import os
import signal
import stat
import struct
import subprocess
import sys
import termios
import time

TIOCM_DTR = 0x0002
TIOCM_RTS = 0x0004
CANDIDATES = (
    "/dev/cu.usbserial-*",
    "/dev/cu.SLAB_USBtoUART*",
    "/dev/cu.wchusbserial*",
    "/dev/cu.usbmodem*",
    "/dev/ttyUSB*",
    "/dev/ttyACM*",
)


def pick_port(explicit):
    """显式优先；否则要求候选唯一（多口时点名列出，不猜）。"""
    if explicit:
        return explicit
    found = sorted(p for pat in CANDIDATES for p in glob.glob(pat))
    if len(found) == 1:
        return found[0]
    if not found:
        sys.exit("未找到串口设备，用 --port 指定")
    sys.exit("多个候选串口，用 --port 指定：\n  " + "\n  ".join(found))


def open_raw(port, baud):
    """raw 8N1 + 清 DTR/RTS（关键：否则芯片可能被按在复位/下载态）。"""
    fd = -1
    try:
        fd = os.open(port, os.O_RDONLY | os.O_NOCTTY | os.O_NONBLOCK)
        a = termios.tcgetattr(fd)
        a[0] = 0
        a[1] = 0
        a[2] = termios.CS8 | termios.CREAD | termios.CLOCAL
        a[3] = 0
        speed = getattr(termios, f"B{baud}")
        a[4] = speed
        a[5] = speed
        termios.tcsetattr(fd, termios.TCSANOW, a)
        fcntl.ioctl(fd, termios.TIOCMBIC, struct.pack("i", TIOCM_DTR | TIOCM_RTS))
        return fd
    except (OSError, termios.error) as e:
        if fd >= 0:
            os.close(fd)
        sys.exit(f"打开串口失败: {port}: {e}")


def open_sink(path):
    """落盘口形制门：普通文件独占（拒符号链接/FIFO/设备，防跟链截断或阻塞）。"""
    try:
        fd = os.open(
            path,
            os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_NOFOLLOW | os.O_NONBLOCK,
            0o644,
        )
    except OSError as e:
        sys.exit(f"打开落盘文件失败: {path}: {e}")
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        sys.exit(f"落盘路径不是普通文件（拒符号链接/FIFO/设备）: {path}")
    return os.fdopen(fd, "wb")


def report(total, printable, sec):
    """收尾自检：可打印率低即点名下一步（不静默返回一堆乱码）。"""
    ratio = printable / total * 100 if total else 0.0
    print(f"\n[console-log] {total}B / {sec:.1f}s printable={ratio:.1f}%", file=sys.stderr)
    if total and ratio < 70:
        print(
            "[console-log] 可打印率低：核对 --baud；固件侧 boot 横幅含 "
            "「console=uart0@…」自证行，读到即日志口正确",
            file=sys.stderr,
        )


def self_test():
    """负例自检：参数缺失/非法值/串口不存在均以稳定退出码与点名词拒绝。"""
    base = [sys.executable, os.path.abspath(__file__)]
    cases = [
        ("非法波特率", ["-b", "12345"], 2, "不支持的波特率"),
        ("缺波特率值", ["-b"], 2, "-b/--baud"),
        ("缺秒数值", ["-s"], 2, "-s/--sec"),
        ("非法秒数值", ["-s", "abc"], 2, "-s/--sec"),
        ("负秒数值", ["-s", "-1"], 2, "-s/--sec"),
        ("nan 秒数值", ["-s", "nan"], 2, "-s/--sec"),
        ("串口不存在", ["-p", "/tmp/rr3-no-such-console-port"], 1, "打开串口失败"),
        ("非串口设备", ["-p", "/dev/null"], 1, "打开串口失败"),
    ]
    bad = 0
    for label, args, want_rc, needle in cases:
        got = subprocess.run(base + args, capture_output=True, text=True, check=False)
        out = got.stdout + got.stderr
        if got.returncode != want_rc or needle not in out:
            print(
                f"FAIL  console-log self-test/{label}"
                f"（期望 rc={want_rc} 含 {needle}，实得 rc={got.returncode}）",
                file=sys.stderr,
            )
            bad += 1
        else:
            print(f"PASS  console-log self-test/{label}（rc={got.returncode}）")
    if bad:
        return 1
    print(f"PASS  console-log 自检 {len(cases)}/{len(cases)}")
    return 0


def sink_test():
    """落盘口形制门负例（S49-427）：符号链接/FIFO 须点名拒且不截断受害者/不挂死。"""
    import tempfile

    bad = 0
    tmp = tempfile.mkdtemp(prefix="rr3-clog-")
    try:
        victim = os.path.join(tmp, "victim.txt")
        with open(victim, "w") as f:
            f.write("ORIGINAL")
        link = os.path.join(tmp, "board.log")
        os.symlink(victim, link)
        fifo = os.path.join(tmp, "board.fifo")
        os.mkfifo(fifo)
        for label, out, want in (
            ("落盘符号链接拒", link, "打开落盘文件失败"),
            ("落盘 FIFO 拒", fifo, "落盘"),
        ):
            try:
                open_sink(out)
                print(f"FAIL  console-log sink-test/{label}（未被拒）", file=sys.stderr)
                bad += 1
            except SystemExit as e:
                msg = str(e.code)
                if want not in msg:
                    print(
                        f"FAIL  console-log sink-test/{label}（缺 {want}，实得 {msg}）",
                        file=sys.stderr,
                    )
                    bad += 1
                else:
                    print(f"PASS  console-log sink-test/{label}（rc=1）")
        with open(victim) as f:
            if f.read() != "ORIGINAL":
                print("FAIL  console-log sink-test/受害者被截断", file=sys.stderr)
                bad += 1
    finally:
        for p in (
            os.path.join(tmp, "victim.txt"),
            os.path.join(tmp, "board.log"),
            os.path.join(tmp, "board.fifo"),
        ):
            try:
                os.unlink(p)
            except OSError:
                pass
        os.rmdir(tmp)
    if bad:
        return 1
    print("PASS  console-log sink-test 2/2")
    return 0


def check_sec(ap, sec):
    """-s 形制门（S49-492）：负数/NaN/Inf 会静默变成"无限采集"或"0 字节即成功"——
    调用方（boot-verify 等）按有界采集设计，负秒会把整条链挂死到外层超时。"""
    if not math.isfinite(sec) or sec < 0:
        ap.error(f"-s/--sec 须为非负有限秒数（0=直到 Ctrl-C），实得 {sec}")


def main():
    ap = argparse.ArgumentParser(description="RR3 板侧串口控制台采集（清 DTR/RTS）")
    ap.add_argument("-p", "--port", help="串口设备（缺省自动探测）")
    ap.add_argument("-b", "--baud", type=int, default=115200)
    ap.add_argument("-s", "--sec", type=float, default=0, help="采集秒数，0=直到 Ctrl-C")
    ap.add_argument("-o", "--out", help="同时落盘到文件")
    args = ap.parse_args()
    if not hasattr(termios, f"B{args.baud}"):
        ap.error(f"不支持的波特率 {args.baud}（termios 无 B{args.baud} 常量）")
    check_sec(ap, args.sec)

    port = pick_port(args.port)
    fd = open_raw(port, args.baud)
    sink = open_sink(args.out) if args.out else None
    stop = {"v": False}
    signal.signal(signal.SIGINT, lambda *_: stop.update(v=True))
    print(f"[console-log] {port} @{args.baud}（已清 DTR/RTS）", file=sys.stderr)

    t0 = time.time()
    total = 0
    printable = 0
    try:
        while not stop["v"] and (args.sec <= 0 or time.time() - t0 < args.sec):
            try:
                chunk = os.read(fd, 8192)
            except BlockingIOError:
                time.sleep(0.005)
                continue
            except OSError as e:
                print(f"[console-log] 读失败: {e}", file=sys.stderr)
                break
            if not chunk:
                time.sleep(0.005)
                continue
            total += len(chunk)
            printable += sum(1 for c in chunk if 32 <= c < 127 or c in (10, 13))
            if sink:
                sink.write(chunk)
                # 逐块落盘：文件对象默认 8KB 缓冲，采集器被 SIGTERM/中断时
                # 最后一段日志会丢（2026-11-23 真板取证时实证），标定行不可丢。
                sink.flush()
            sys.stdout.write(chunk.decode("utf-8", "replace"))
            sys.stdout.flush()
    finally:
        os.close(fd)
        if sink:
            sink.close()
    report(total, printable, time.time() - t0)


if __name__ == "__main__":
    if "--self-test" in sys.argv[1:]:
        rc = self_test()
        sys.exit(rc or sink_test())
    main()
