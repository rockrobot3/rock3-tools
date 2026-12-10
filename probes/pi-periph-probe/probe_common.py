# SPDX-License-Identifier: Apache-2.0
"""树莓派探针公共层——波特率解析 / 开口 / 收流 / 帧扫描与字节分类的唯一实现。

本目录六支探针此前各自复制了一套 `baud_of` / termios 开口 / `pump` / 帧扫描，
同一判据在不同脚本里含义不同（典型：混跑把命令回包文本逐字节计成「头失配」，
数值失真；收尾固定 pump 2s 导致回包计数系统性偏低）。抽到这里后，判据只有一份
实现，改一次全目录一致。

三个真值口径（后续任何探针都必须用这里的定义，不得再各写一套）：

1. **帧面**：magic、头长与各字段偏移见 [`envelope_gen.py`](envelope_gen.py)
   ——由 `rock3-contracts/wire/envelope.schema.json` 生成，探针侧零手抄。帧与帧之间的字节
   不是「坏头」，而是一个待分类的**段**。
2. **段分类**（[`classify_segment`]）：段内全部字节都是可打印 ASCII（0x20–0x7E
   加 CR/LF/TAB）→ 判为**行面回包文本**（合法流量，不计误码）；段内出现任何非
   可打印字节 → 判为**乱码段**（这才是线面误码的证据，并保留样本）。
3. **收尾**（[`drain_until_quiet`]）：连续 `quiet` 秒无新字节才认为回包到齐，
   固定时长收尾（原先 2s）会把末轮回包截断，制造「假丢包」。

用法（其他探针）::

    from probe_common import baud_of, open_tty, pump, drain_until_quiet, scan_frames
"""
import base64
import fcntl
import json
import os
import re
import select
import struct
import sys
import termios
import time
import zlib

# 帧面常量只读生成物（真值点 rock3-contracts/wire/envelope.schema.json；重生成与漂移
# 检查由 rr3-codegen --check 承担，探针里不再写第二份）。
from envelope_gen import (
    HEADER_LEN, LEN_PAYLOAD_CRC32, LEN_PAYLOAD_LEN, MAGIC, OFF_PAYLOAD_CRC32,
    OFF_PAYLOAD_LEN,
)

#: 探针侧坏头防御上限（B）：坏头里读出的长度不可信，超出单帧实测量级的直接
#: 判坏头跳过。**不是**协议上限——协议上限见契约 payload_len 注（64 MiB）。
MAX_PAYLOAD = 20000


def baud_of(name):
    """档名 → speed_t：Linux 取 termios 常量；macOS 的 termios 无 921600+ 常量，直接用数值。"""
    if hasattr(termios, name):
        return getattr(termios, name)
    if name.startswith("B") and name[1:].isdigit():
        return int(name[1:])
    raise SystemExit("未知波特率档名: " + name)


def baud_from_argv_or_env(argv_index=1, env_key="RR3_PROBE_BAUD", default="B1500000"):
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


def is_text_byte(b):
    """该字节是否可能属于行面文本：ASCII 可打印 + CR/LF/TAB，**或任意 >=0x80 字节**。

    板面的 ERR 文案含中文（如 `ERR unknown angle 0-180（…）`、`ERR unknown cmd "NAN"（…）`），
    纯 ASCII 判据会把整段判成乱码、连带丢掉段内全部回包行（实测凭空多出
    `missing=136` / `乱码=2641B`）。高字节的合法性由 [`classify_segment`] 的 UTF-8 解码把关。
    """
    return 0x20 <= b <= 0x7E or b in (0x0A, 0x0D, 0x09) or b >= 0x80


def classify_segment(seg):
    """段分类：线面文本 → "text"；含控制字节或非法 UTF-8 → "noise"。

    判据（顺序执行，任一命中即 noise）：
    1. 出现 C0 控制字符（除 CR/LF/TAB）或 DEL(0x7F)——这类字节在协议文本里不可能出现，
       是线面误码的典型签名（起始位误判常产生 0x00/0x7F 一类）；
    2. 整段不能按 UTF-8 解码——中文是合法文本，随机坏字节会破坏多字节序列。
    两条都过 = 合法行面文本，不计误码。
    """
    for b in seg:
        if b < 0x20 and b not in (0x0A, 0x0D, 0x09):
            return "noise"
        if b == 0x7F:
            return "noise"
    try:
        bytes(seg).decode("utf-8")
    except UnicodeDecodeError:
        return "noise"
    return "text"


def _account_segment(st, seg):
    """把帧外字节段记账：文本段入 `text_bytes`/`lines`，乱码段入 `noise_bytes`。"""
    if not seg:
        return
    if classify_segment(seg) == "text":
        st["text_bytes"] += len(seg)
        st["lines"].extend(
            ln.decode("ascii", "replace") for ln in bytes(seg).split(b"\r\n") if ln.strip()
        )
    else:
        st["noise_bytes"] += len(seg)
        if len(st["noise_samples"]) < 3:
            st["noise_samples"].append(bytes(seg[:24]))


def _new_stats():
    """初始化扫描统计 dict（帧面与段口径的全部计数键）。"""
    return {
        "frames": 0, "seqs": [], "lens": [], "torn": 0, "leading": 0,
        "text_bytes": 0, "noise_bytes": 0, "noise_samples": [], "lines": [],
        "crc_bad": 0, "crc_samples": [],
    }


def _feed_frame(st, buf, i, plen):
    """解析并记账 i 处已确认完整的一帧，返回下一帧偏移。"""
    p = bytes(buf[i + HEADER_LEN:i + HEADER_LEN + plen])
    st["frames"] += 1
    # 载荷 CRC32（与固件 `rr3_crc32` 同一算法：zlib.crc32 = IEEE 反射多项式）
    declared = int.from_bytes(
        buf[i + OFF_PAYLOAD_CRC32:i + OFF_PAYLOAD_CRC32 + LEN_PAYLOAD_CRC32], "little")
    actual = zlib.crc32(p) & 0xFFFF_FFFF
    if declared != actual:
        st["crc_bad"] += 1
        if len(st["crc_samples"]) < 3:
            st["crc_samples"].append((declared, actual))
    m = re.search(rb'"seq":(\d+)', p)
    if m:
        st["seqs"].append(int(m.group(1)))
    b = re.search(rb'"pcm_b64":"([^"]*)"', p)
    if b:
        s = b.group(1)
        # 流尾截断片会抓出半截 b64（padding 非法）——记 -1 不算板缺陷
        try:
            st["lens"].append(len(base64.b64decode(s + b"=" * ((4 - len(s) % 4) % 4))))
        except Exception:
            st["lens"].append(-1)
    else:
        st["lens"].append(-2)
    return i + HEADER_LEN + plen


def _scan_step(st, buf, i, n):
    """从 i 推进一个帧起点，返回下一位置（None=尾部截断）。"""
    if buf[i:i + 4] != MAGIC:
        j = buf.find(MAGIC, i + 1)
        if j < 0:
            j = n
        _account_segment(st, buf[i:j])
        return j
    status, plen = frame_at(buf, i)
    if status == "bad":
        st["torn"] += 1
        return i + 1
    if status == "short":
        st["torn"] += 1
        return None
    return _feed_frame(st, buf, i, plen)


def scan_frames(buf):
    """扫描音频帧并按段分类统计。返回 dict（键见下）。

    帧面统计：`frames` / `seqs` / `lens`（PCM 字节数；-1=截断片、-2=无 b64 字段）/
    `torn`（坏长度或尾部截断）/ `leading`（首帧前字节数，仅长度，内容计入下方口径）。
    口径统计：`text_bytes`（行面回包文本字节，合法）/ `noise_bytes`（乱码段字节，
    误码证据）/ `noise_samples`（乱码段原文样本，最多 3 条）/ `lines`（文本段里
    切出的行，**回包计数必须只用这里**——按整条解码文本切行会把帧载荷 JSON 和
    回包挤进同一「行」，制造假 mangled）。
    `text_bytes` 覆盖**全部**帧外字节：首帧前的启动残段、帧间段、末帧后的尾段。
    """
    n = len(buf)
    first = buf.find(MAGIC)
    st = _new_stats()
    if first < 0:
        st["leading"] = n
        _account_segment(st, buf)
        return st
    st["leading"] = first
    _account_segment(st, buf[:first])
    i = first
    while i + HEADER_LEN <= n:
        nxt = _scan_step(st, buf, i, n)
        if nxt is None:
            break
        i = nxt
    # 末帧之后的尾段（AUDIO OFF 回包等）同样是帧外字节，必须入账
    _account_segment(st, buf[i:])
    return st


def seq_gaps(seqs):
    """相邻 seq 不连续计数（断档）。"""
    return sum(1 for x, y in zip(seqs, seqs[1:]) if y != x + 1)


def fmt_noise(st):
    """乱码段的可读摘要（无乱码时返回空串）。"""
    if not st["noise_bytes"]:
        return ""
    samples = " | ".join(repr(s) for s in st["noise_samples"])
    return "乱码=%dB 样本: %s" % (st["noise_bytes"], samples)


def frame_at(buf, i):
    """`buf[i:]` 的帧边界判定：返回 `(status, plen)`，`status ∈ {"ok","bad","short"}`。

    - `ok`：magic 在位、载荷长度合法且整帧到齐，`plen` 可直接用；
    - `bad`：长度非法（0 或超帽）——判伪 magic，调用方从 `i+1` 续找；
    - `short`：头或载荷不完整——残尾留队，等下一块字节。

    单点理由（批866）：这段三态判定原先在 `_scan_step`、`parse_pcm_stream` 与
    `longrun.py` 的变体里各写一遍（纯数据探针的 long-run 版还带 CRC 分层账）。
    三处独立演化时，"哪一态该记 torn、哪一态该留队"迟早各说一套——最坏是
    长跑探针把残尾当坏帧丢掉，把线面误码报成"探针丢帧"。
    """
    n = len(buf)
    if i + len(MAGIC) > n:
        # 连 magic 都凑不齐（含 i == n 的"刚好读完"）：残尾留队，不是坏帧——
        # 判成 bad 会让调用方把已消费前缀当成未消费（缓冲只增不减）。
        return "short", 0
    if buf[i:i + len(MAGIC)] != MAGIC:
        return "bad", 0
    if i + HEADER_LEN > n:
        return "short", 0
    plen = int.from_bytes(
        buf[i + OFF_PAYLOAD_LEN:i + OFF_PAYLOAD_LEN + LEN_PAYLOAD_LEN], "little")
    if plen == 0 or plen > MAX_PAYLOAD:
        return "bad", 0
    if i + HEADER_LEN + plen > n:
        return "short", 0
    return "ok", plen


def parse_pcm_stream(buf):
    """就地消费 `buf`（bytearray，跨读取块持久）里的完整音频帧，返回
    `(样本对列表 [(l,r), ...], 本段解析失败数)`；不完整尾帧**保留**在缓冲里。

    单点理由（批863）：`doa_probe.py` 与 `voice_respond.py` 各持一份逐字相同的
    拷贝（当时 voice_respond 还是未提交在改件，注释里写了"独立拷贝"），两处边界
    判据一旦漂移，"同一段流一支探针能解、另一支解不出"就无从归因。现收口到本
    函数：帧边界（magic/头长/载荷长/坏长度跳过）与解码（b64 → int16 立体声对）
    只有这一个实现，两支探针各自只保留自己的计数落账。

    轮转守卫（原 doa_probe 独有，现两支共用）：整块无 magic 且积压超 64 KiB
    时清到只剩尾部 3 字节——3 字节恰好覆盖跨块的半个 magic；不清会让非帧文本
    撑爆内存。首版 bug 教训保留在调用方注释：帧 11KB 而单次 read ~4KB，必须
    游标推进，不能"每次清缓冲再整帧解析"。
    """
    out = []
    errors = 0
    i = buf.find(MAGIC)
    while i >= 0:
        status, plen = frame_at(buf, i)
        if status == "short":
            break  # 头/载荷不完整：留到下一轮
        if status == "bad":
            i = buf.find(MAGIC, i + 1)  # 坏长度或非 magic：跳过
            continue
        body = buf[i + HEADER_LEN:i + HEADER_LEN + plen]
        try:
            v = json.loads(bytes(body[2:]))
            s = v["pcm_b64"]
            # s 是 str（json 解出）——拼 padding 前必须 encode；str+bytes 的
            # TypeError 曾被裸 except 吞掉导致全程 0 样本（fail-visible 教训）
            pcm = base64.b64decode(s.encode() + b"=" * ((4 - len(s) % 4) % 4))
            ints = memoryview(pcm).cast("h")
            out.extend(zip(ints[0::2], ints[1::2]))
        except Exception as e:
            if errors == 0:
                print(f"  !! 首个解析失败（后续静默计数）: {e!r}")
            errors += 1
        i = i + HEADER_LEN + plen  # 下一帧紧跟（板上背靠背）
    if i > 0:
        del buf[:i]  # 消费掉已解析/已跳过的前缀，残尾（半帧）留队
    elif i < 0 and len(buf) > 65536:
        del buf[:-3]
    return out, errors


def _frame_bytes(pcm):
    """自检用：按帧面真值拼一枚合法帧（载荷 = 2 字节前缀 + JSON）。"""
    body = b"\x00\x00" + json.dumps({"pcm_b64": base64.b64encode(pcm).decode()}).encode()
    hdr = bytearray(HEADER_LEN)
    hdr[:len(MAGIC)] = MAGIC
    hdr[OFF_PAYLOAD_LEN:OFF_PAYLOAD_LEN + LEN_PAYLOAD_LEN] = len(body).to_bytes(
        LEN_PAYLOAD_LEN, "little")
    return bytes(hdr) + body


def self_test():
    """合成流自检（不触板、不触串口）：边界三态 / 完整帧 / 残尾 / 坏长度 / 轮转守卫。"""
    ok = 0
    pcm = b"\x01\x00\x02\x00\x03\x00\x04\x00"  # 4 个 int16 → 两对立体声样本
    one = _frame_bytes(pcm)

    # 边界三态（批866）：同一判据供 scan_frames / parse_pcm_stream / longrun 三处用。
    bad_len = bytearray(HEADER_LEN)
    bad_len[:len(MAGIC)] = MAGIC  # plen 全 0
    st_ok, plen_ok = frame_at(one, 0)
    st_bad, _ = frame_at(bytes(bad_len), 0)
    st_short, _ = frame_at(one[:8], 0)
    st_nomagic, _ = frame_at(b"zzzz", 0)
    good = (st_ok, plen_ok) == ("ok", len(one) - HEADER_LEN) and \
        (st_bad, st_short, st_nomagic) == ("bad", "short", "bad")
    print(("PASS  " if good else "FAIL  ")
          + f"边界三态 ok/bad/short（实得 {st_ok}/{st_bad}/{st_short}/{st_nomagic}）")
    ok += 0 if good else 1

    buf = bytearray(one + one)
    pairs, errs = parse_pcm_stream(buf)
    good = len(pairs) == 4 and errs == 0 and len(buf) == 0
    print(("PASS  " if good else "FAIL  ") + f"两枚完整帧→4 对样本、缓冲清零（实得 {len(pairs)} 对/{errs} 错/剩 {len(buf)}B）")
    ok += 0 if good else 1

    buf = bytearray(one + one[:8])
    pairs, errs = parse_pcm_stream(buf)
    good = len(pairs) == 2 and errs == 0 and len(buf) == 8
    print(("PASS  " if good else "FAIL  ") + f"残尾保留：首帧出 2 对、尾部 8B 留队（实得 {len(pairs)} 对/剩 {len(buf)}B）")
    ok += 0 if good else 1

    bad = bytearray(bytearray(HEADER_LEN))
    bad[:len(MAGIC)] = MAGIC  # plen 全 0 = 坏长度
    buf = bytearray(bytes(bad) + one)
    pairs, errs = parse_pcm_stream(buf)
    good = len(pairs) == 2 and errs == 0 and len(buf) == 0
    print(("PASS  " if good else "FAIL  ") + f"坏长度伪 magic 跳过、后续帧照解（实得 {len(pairs)} 对/{errs} 错）")
    ok += 0 if good else 1

    buf = bytearray(b"\x00" * 70000)
    pairs, errs = parse_pcm_stream(buf)
    good = not pairs and not errs and len(buf) == 3
    print(("PASS  " if good else "FAIL  ") + f"无 magic 积压 70KB 清到 3B（实得 {len(buf)}B）")
    ok += 0 if good else 1

    # 统计面与边界同源（批866）：帧外文本仍按行面记账、不进误码——改成共用
    # frame_at 后这条必须照旧，否则所有带宽/误码探针的口径一起漂。
    st = scan_frames(b"OK line\n" + one + b"tail\n")
    good = st["frames"] == 1 and st["text_bytes"] == len(b"OK line\ntail\n") \
        and st["noise_bytes"] == 0 and st["lines"] == ["OK line\n", "tail\n"]
    print(("PASS  " if good else "FAIL  ")
          + f"scan_frames 帧外文本按行面记账（实得 frames={st['frames']} text={st['text_bytes']} noise={st['noise_bytes']}）")
    ok += 0 if good else 1
    return 0 if ok == 0 else 1


if __name__ == "__main__":
    if "--self-test" in sys.argv[1:]:
        sys.exit(self_test())
    print("用法: python3 probe_common.py --self-test（公共层不单独运行，供各探针 import）")
    sys.exit(2)
