# SPDX-License-Identifier: Apache-2.0
"""探针串口面（批916 自 `probe_common.py` 拆出）：波特率解析 / termios 开口 /
收流泵与静默收尾的唯一实现。帧面/段分类/PCM/自检留主册；本册无帧语义，
`probe_common` 经 `import *` 再导出，十支探针的 `from probe_common import
open_tty, pump, ...` 路径不变。"""

import fcntl
import os
import select
import struct
import sys
import termios
import time

def baud_of(name):
    """档名 → speed_t：Linux 取 termios 常量；macOS 的 termios 无 921600+ 常量，直接用数值。"""
    if hasattr(termios, name):
        return getattr(termios, name)
    if name.startswith("B") and name[1:].isdigit():
        return int(name[1:])
    raise SystemExit("未知波特率档名: " + name)


def baud_arg_or_env(argv_index=1, env_key="RR3_PROBE_BAUD", default="B1500000"):
    """命令行第 N 位优先，其次 env，最后缺省档（缺省与板固件 `UART2_BAUD_HZ` 同档）。

    `argv_index=None` 表示**只读 env**——留位置参数给别的用途（如 u3_capture 的
    输出文件路径），避免把路径误当档名。
    """
    if argv_index is not None and len(sys.argv) > argv_index:
        return baud_of(sys.argv[argv_index])
    return baud_of(os.environ.get(env_key, default))


def open_tty(dev, baud):
    """裸 termios 开口（8N1，无流控，非阻塞，VMIN=0/VTIME=0）。返回 fd。

    macOS 的 termios 只认到 B230400（更高档没有常量，直接传 1500000 会
    `tcsetattr: Invalid argument`）；FTDI/部分 VCP 驱动用 `IOSSIOSPEED` 设
    非标波特率。故 Darwin 上 >230400 档：先用 B230400 过 termios 配置，
    再 ioctl 到目标档。Linux 不受影响（termios 有 B1500000 等常量）。
    """
    fd = os.open(dev, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
    a = termios.tcgetattr(fd)
    a[0] = 0  # iflag
    a[1] = 0  # oflag
    a[2] = termios.CS8 | termios.CREAD | termios.CLOCAL
    a[3] = 0  # lflag
    speed = baud
    if sys.platform == "darwin" and int(baud) > 230400:
        speed = termios.B230400
    a[4] = speed
    a[5] = speed
    a[6][termios.VMIN] = 0
    a[6][termios.VTIME] = 0
    termios.tcsetattr(fd, termios.TCSANOW, a)
    if sys.platform == "darwin" and int(baud) > 230400:
        # ioss.h：IOSSIOSPEED = _IOW('T', 2, speed_t)；speed_t 64 位为 unsigned long，
        # 32 位变体走 IOSSIOSPEED_32。FTDI 驱动实测 64 位路径可用。
        try:
            fcntl.ioctl(fd, 0x80085402, struct.pack("@Q", int(baud)))
        except OSError:
            fcntl.ioctl(fd, 0x80045402, struct.pack("@I", int(baud)))
    termios.tcflush(fd, termios.TCIOFLUSH)
    return fd


def flush_input(fd):
    """清空接收侧残留字节。

    **起流前必调**：否则缓冲里可能压着上一轮/开机横幅的残段，缓冲区会从一帧的
    中间开始，帧头保留区的零字节会被口径误判成「乱码」（实测 11124B 假乱码）。
    这是消除假象的构造性做法，不靠事后按长度猜。
    """
    termios.tcflush(fd, termios.TCIFLUSH)


def read_avail(fd, timeout):
    """等就绪再读一次（非阻塞口，读空返回 b""）。"""
    r, _, _ = select.select([fd], [], [], timeout)
    if not r:
        return b""
    try:
        return os.read(fd, 16384)
    except BlockingIOError:
        return b""


def pump(fd, sec):
    """固定时长收流（仅用于已知时长的短动作，如吸收启动横幅）。"""
    out = b""
    t0 = time.time()
    while time.time() - t0 < sec:
        d = read_avail(fd, 0.05)
        if d:
            out += d
    return out


def drain_until_quiet(fd, quiet=0.8, cap=4.0):
    """收流直到连续 `quiet` 秒无新字节（或达 `cap` 秒上限）。

    这是**收尾的唯一正确做法**：固定时长收尾会在回包还压在线上时提前返回，
    表现为「回包 OK 计数偏低」这种假丢包。
    """
    out = b""
    t0 = time.time()
    t_last = t0
    while True:
        d = read_avail(fd, 0.05)
        now = time.time()
        if d:
            out += d
            t_last = now
        if now - t_last >= quiet or now - t0 >= cap:
            return out


