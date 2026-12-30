// SPDX-License-Identifier: Apache-2.0
//! OLED 16px 点阵字库查找（ASCII + GB2312 汉字/符号，GNU Unifont 生成）。
//!
//! 数据文件 `assets/oled_font16.bin` 由 `tools/gen_font16.py` 确定性生成；
//! 本模块只做零拷贝查表：宽字 16x16（宽 16）、窄字 8x16（宽 8），未知码点
//! 返回 None（调用方画 '?' 占位，fail-closed 不越界）。

const DATA: &[u8] = include_bytes!("../assets/oled_font16.bin");
const HEADER: usize = 12;
const RECORD: usize = 37;
const GLYPH_RECORD_OFF: usize = 5;
const GLYPH_BYTES: usize = 32;

fn count() -> usize {
    let b = [DATA[8], DATA[9], DATA[10], DATA[11]];
    u32::from_le_bytes(b) as usize
}

fn record(idx: usize) -> Option<(u32, u8, &'static [u8])> {
    if idx >= count() || HEADER + (idx + 1) * RECORD > DATA.len() {
        return None;
    }
    let off = HEADER + idx * RECORD;
    let cp = u32::from_le_bytes([DATA[off], DATA[off + 1], DATA[off + 2], DATA[off + 3]]);
    let width = DATA[off + 4];
    let g = &DATA[off + GLYPH_RECORD_OFF..off + GLYPH_RECORD_OFF + GLYPH_BYTES];
    Some((cp, width, g))
}

/// 查字模：返回 `(点阵宽 8/16, 32B 字模)`；窄字仅前 16B 有效（每行 1B）。
pub fn rr3_font16_glyph(ch: char) -> Option<(u8, &'static [u8])> {
    let cp = u32::from(ch);
    if cp > 0xFFFF {
        return None;
    }
    let (mut lo, mut hi) = (0usize, count());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let (c, w, g) = record(mid)?;
        if c == cp {
            return Some((w, g));
        }
        if c < cp {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    None
}

/// 宽/窄判据：字库已知取实际宽，未知字符按 ASCII 窄、其余宽占位。
pub fn rr3_font16_width(ch: char) -> usize {
    if let Some((w, _)) = rr3_font16_glyph(ch) {
        return w as usize;
    }
    if (ch as u32) <= 0x7E {
        8
    } else {
        16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font16_known_glyphs() {
        let (w, g) = rr3_font16_glyph('A').expect("ASCII 在库");
        assert_eq!(w, 8);
        assert!(g[..16].iter().any(|&b| b != 0));
        let (w, g) = rr3_font16_glyph('中').expect("汉字在库");
        assert_eq!(w, 16);
        assert!(g.iter().any(|&b| b != 0));
        let (w, g) = rr3_font16_glyph('，').expect("中文标点在库");
        assert_eq!(w, 16);
        assert!(g.iter().any(|&b| b != 0));
        assert!(rr3_font16_glyph('😀').is_none());
        assert_eq!(rr3_font16_width('A'), 8);
        assert_eq!(rr3_font16_width('中'), 16);
    }
}
