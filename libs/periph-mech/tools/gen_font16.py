#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""生成 OLED 16px 点阵字库（ASCII + GB2312 汉字/符号）。

数据源：GNU Unifont /usr/share/unifont/unifont.hex（GPLv2+ with font exception）。
输出：assets/oled_font16.bin

格式（小端）：
  magic 8B "RR3F16\\0\\0" | count u32
  count × 37B：codepoint u32 | width u8 (8/16) | glyph[32]
  narrow（8x16）：glyph[0..16] 每行 1 字节，高位在左；宽字（16x16）：每行 2 字节。
"""
import pathlib
import struct
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = pathlib.Path("/usr/share/unifont/unifont.hex")
OUT = ROOT / "assets" / "oled_font16.bin"
EXTRA = "，。！？：；、（）【】《》“”‘’…—·～￥℃°±×÷←→↑↓●○★☆✓✔✕"


def load_hex(path):
    tab = {}
    for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
        if ":" not in line:
            continue
        cp_s, bits = line.split(":", 1)
        try:
            cp = int(cp_s, 16)
        except ValueError:
            continue
        if len(bits) not in (32, 64):
            continue
        tab[cp] = bytes.fromhex(bits)
    return tab


def wanted_cps():
    cps = set(range(0x20, 0x7F))
    for cp in range(0x80, 0x10000):
        try:
            chr(cp).encode("gb2312")
        except (UnicodeEncodeError, ValueError):
            continue
        cps.add(cp)
    for ch in EXTRA:
        cps.add(ord(ch))
    return sorted(cps)


def build():
    tab = load_hex(SRC)
    rows = []
    for cp in wanted_cps():
        g = tab.get(cp)
        if not g:
            continue
        if len(g) == 16:
            width, glyph = 8, g + bytes(16)
        else:
            width, glyph = 16, g
        rows.append((cp, width, glyph))
    out = bytearray(b"RR3F16\0\0")
    out += struct.pack("<I", len(rows))
    for cp, width, glyph in rows:
        out += struct.pack("<IB", cp, width) + glyph
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_bytes(out)
    print(f"font16: {len(rows)} glyphs -> {OUT} ({len(out)} B)")


if __name__ == "__main__":
    if not SRC.exists():
        sys.exit(f"missing {SRC} (apt-get install unifont)")
    build()
