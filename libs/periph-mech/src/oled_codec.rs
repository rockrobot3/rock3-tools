// SPDX-License-Identifier: Apache-2.0
//! OLED 纯编码机制（P0-A A2 自板档适配层迁入）——128×64、页寻址控制器。
//!
//! 本模块只产出**页缓冲**与**命令序列字节**：字模、文本行排版、8×8 点阵放大、
//! 初始化序、亮度命令。真正的 I2C 事务、分块、重试与总线自愈全在适配层
//! （它们操作平台驱动/引脚，不是编码）；策略量（每页字符数、行数、初始亮度）
//! 一律按参传入。

/// 单页字节数（128 列 × 8 行，页内 bit0 = 页顶）。
pub const RR3_OLED_PAGE_BYTES: usize = 128;

/// 全零页（清屏页；页写缓冲的确定性起点）。
pub const RR3_OLED_ZERO_PAGE: [u8; RR3_OLED_PAGE_BYTES] = [0u8; RR3_OLED_PAGE_BYTES];

// ---------------------------------------------------------------------------
// 5x7 字模（ASCII 32–126，经典公共域 glcdfont 表；每字符 5 列 LSB 在左）
// ---------------------------------------------------------------------------

/// 可见 ASCII 字模表（95 字形 × 5 列）。
pub const RR3_FONT5X7: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x00, 0x00, 0x5F, 0x00, 0x00], // !
    [0x00, 0x07, 0x00, 0x07, 0x00], // "
    [0x14, 0x7F, 0x14, 0x7F, 0x14], // #
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], // $
    [0x23, 0x13, 0x08, 0x64, 0x62], // %
    [0x36, 0x49, 0x55, 0x22, 0x50], // &
    [0x00, 0x05, 0x03, 0x00, 0x00], // '
    [0x00, 0x1C, 0x22, 0x41, 0x00], // (
    [0x00, 0x41, 0x22, 0x1C, 0x00], // )
    [0x14, 0x08, 0x3E, 0x08, 0x14], // *
    [0x08, 0x08, 0x3E, 0x08, 0x08], // +
    [0x00, 0x50, 0x30, 0x00, 0x00], // ,
    [0x08, 0x08, 0x08, 0x08, 0x08], // -
    [0x00, 0x60, 0x60, 0x00, 0x00], // .
    [0x20, 0x10, 0x08, 0x04, 0x02], // /
    [0x3E, 0x51, 0x49, 0x45, 0x3E], // 0
    [0x00, 0x42, 0x7F, 0x40, 0x00], // 1
    [0x42, 0x61, 0x51, 0x49, 0x46], // 2
    [0x21, 0x41, 0x45, 0x4B, 0x31], // 3
    [0x18, 0x14, 0x12, 0x7F, 0x10], // 4
    [0x27, 0x45, 0x45, 0x45, 0x39], // 5
    [0x3C, 0x4A, 0x49, 0x49, 0x30], // 6
    [0x01, 0x71, 0x09, 0x05, 0x03], // 7
    [0x36, 0x49, 0x49, 0x49, 0x36], // 8
    [0x06, 0x49, 0x49, 0x29, 0x1E], // 9
    [0x00, 0x36, 0x36, 0x00, 0x00], // :
    [0x00, 0x56, 0x36, 0x00, 0x00], // ;
    [0x08, 0x14, 0x22, 0x41, 0x00], // <
    [0x14, 0x14, 0x14, 0x14, 0x14], // =
    [0x00, 0x41, 0x22, 0x14, 0x08], // >
    [0x02, 0x01, 0x51, 0x09, 0x06], // ?
    [0x32, 0x49, 0x79, 0x41, 0x3E], // @
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // A
    [0x7F, 0x49, 0x49, 0x49, 0x36], // B
    [0x3E, 0x41, 0x41, 0x41, 0x22], // C
    [0x7F, 0x41, 0x41, 0x22, 0x1C], // D
    [0x7F, 0x49, 0x49, 0x49, 0x41], // E
    [0x7F, 0x09, 0x09, 0x09, 0x01], // F
    [0x3E, 0x41, 0x49, 0x49, 0x7A], // G
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // H
    [0x00, 0x41, 0x7F, 0x41, 0x00], // I
    [0x20, 0x40, 0x41, 0x3F, 0x01], // J
    [0x7F, 0x08, 0x14, 0x22, 0x41], // K
    [0x7F, 0x40, 0x40, 0x40, 0x40], // L
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // M
    [0x7F, 0x04, 0x08, 0x10, 0x7F], // N
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // O
    [0x7F, 0x09, 0x09, 0x09, 0x06], // P
    [0x3E, 0x41, 0x51, 0x21, 0x5E], // Q
    [0x7F, 0x09, 0x19, 0x29, 0x46], // R
    [0x46, 0x49, 0x49, 0x49, 0x31], // S
    [0x01, 0x01, 0x7F, 0x01, 0x01], // T
    [0x3F, 0x40, 0x40, 0x40, 0x3F], // U
    [0x1F, 0x20, 0x40, 0x20, 0x1F], // V
    [0x3F, 0x40, 0x38, 0x40, 0x3F], // W
    [0x63, 0x14, 0x08, 0x14, 0x63], // X
    [0x07, 0x08, 0x70, 0x08, 0x07], // Y
    [0x61, 0x51, 0x49, 0x45, 0x43], // Z
    [0x00, 0x7F, 0x41, 0x41, 0x00], // [
    [0x02, 0x04, 0x08, 0x10, 0x20], // '\'
    [0x00, 0x41, 0x41, 0x7F, 0x00], // ]
    [0x04, 0x02, 0x01, 0x02, 0x04], // ^
    [0x40, 0x40, 0x40, 0x40, 0x40], // _
    [0x00, 0x01, 0x02, 0x04, 0x00], // `
    [0x20, 0x54, 0x54, 0x54, 0x78], // a
    [0x7F, 0x48, 0x44, 0x44, 0x38], // b
    [0x38, 0x44, 0x44, 0x44, 0x20], // c
    [0x38, 0x44, 0x44, 0x48, 0x7F], // d
    [0x38, 0x54, 0x54, 0x54, 0x18], // e
    [0x08, 0x7E, 0x09, 0x01, 0x02], // f
    [0x0C, 0x52, 0x52, 0x52, 0x3E], // g
    [0x7F, 0x08, 0x04, 0x04, 0x78], // h
    [0x00, 0x44, 0x7D, 0x40, 0x00], // i
    [0x20, 0x40, 0x44, 0x3D, 0x00], // j
    [0x7F, 0x10, 0x28, 0x44, 0x00], // k
    [0x00, 0x41, 0x7F, 0x40, 0x00], // l
    [0x7C, 0x04, 0x18, 0x04, 0x78], // m
    [0x7C, 0x08, 0x04, 0x04, 0x78], // n
    [0x38, 0x44, 0x44, 0x44, 0x38], // o
    [0x7C, 0x14, 0x14, 0x14, 0x08], // p
    [0x08, 0x14, 0x14, 0x18, 0x7C], // q
    [0x7C, 0x08, 0x04, 0x04, 0x08], // r
    [0x48, 0x54, 0x54, 0x54, 0x20], // s
    [0x04, 0x3F, 0x44, 0x40, 0x20], // t
    [0x3C, 0x40, 0x40, 0x20, 0x7C], // u
    [0x1C, 0x20, 0x40, 0x20, 0x1C], // v
    [0x3C, 0x40, 0x30, 0x40, 0x3C], // w
    [0x44, 0x28, 0x10, 0x28, 0x44], // x
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // y
    [0x44, 0x64, 0x54, 0x4C, 0x44], // z
    [0x00, 0x08, 0x36, 0x41, 0x00], // {
    [0x00, 0x00, 0x7F, 0x00, 0x00], // |
    [0x00, 0x41, 0x36, 0x08, 0x00], // }
    [0x08, 0x08, 0x2A, 0x1C, 0x08], // ~
];

/// 可见 ASCII 取字模（其余一律空格字形——fail-closed，不越表下标）。
pub fn rr3_glyph(c: u8) -> [u8; 5] {
    let idx = match c {
        0x20..=0x7E => (c - 0x20) as usize,
        _ => 0,
    };
    RR3_FONT5X7[idx]
}

// ---------------------------------------------------------------------------
// 页缓冲编码
// ---------------------------------------------------------------------------

/// 文本行 → 单页缓冲（行号 `row` 映射页 `row*2`；每字符 5px 字模 + 1px 空列）。
/// `cols` 为每行字符数上限（超出截断），`rows` 为合法行数上限（越界点名回 Err
/// ——fail-closed，不静默落页）。
pub fn rr3_text_page(
    row: usize,
    text: &[u8],
    rows: usize,
    cols: usize,
) -> Result<[u8; RR3_OLED_PAGE_BYTES], String> {
    if row >= rows {
        return Err(format!("文本行号越界: {row}"));
    }
    let mut buf = RR3_OLED_ZERO_PAGE;
    let mut col = 0usize;
    for &c in text.iter().take(cols) {
        if col + 6 > RR3_OLED_PAGE_BYTES {
            break;
        }
        buf[col..col + 5].copy_from_slice(&rr3_glyph(c));
        col += 6;
    }
    Ok(buf)
}

/// 8×8 点阵帧 → 8 页缓冲（中央 64×64 放大）：源帧每像素横向铺 8 列、纵向铺 8 行，
/// 落在列 32..96 × 全 8 页；页 p 全部 8 个位行同显源行 p。位序映射：源字节
/// bit7 = 行最左 ↔ 目标列 x=32 处——方向不镜像；页内列字节 bit0 = 页顶。
/// 两侧留白清零（居中不残影）。
pub fn rr3_frame_pages(frame: &[u8; 8]) -> [[u8; RR3_OLED_PAGE_BYTES]; 8] {
    let mut pages = [RR3_OLED_ZERO_PAGE; 8];
    for (page, buf) in pages.iter_mut().enumerate() {
        let src = frame[page];
        for (x, cell) in buf.iter_mut().enumerate().skip(32).take(64) {
            let c = (x - 32) / 8;
            *cell = if (src >> (7 - c)) & 1 == 1 { 0xFF } else { 0 };
        }
    }
    pages
}

/// 16px 整屏文本（128×64，最多 4 行）：ASCII 8px、中文/全角 16px，按像素宽
/// 自动折行并保留 `\n`；未知名画 `?` 占位不越界。返回 8 页缓冲（行 r 占页
/// r*2/r*2+1，全屏文字与表情/角度/点阵模式互斥，不与额外信息叠加）。
pub fn rr3_text_pages16(text: &str, rows: usize) -> [[u8; RR3_OLED_PAGE_BYTES]; 8] {
    let mut pages = [RR3_OLED_ZERO_PAGE; 8];
    let (mut r, mut x) = (0usize, 0usize);
    let max_rows = rows.min(4);
    for ch in text.chars() {
        if r >= max_rows {
            break;
        }
        if ch == '\n' {
            r += 1;
            x = 0;
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let w = crate::font16::rr3_font16_width(ch);
        if x + w > RR3_OLED_PAGE_BYTES {
            r += 1;
            x = 0;
            if r >= max_rows {
                break;
            }
        }
        rr3_blit_glyph(&mut pages, x, r, ch, w);
        x += w;
    }
    pages
}

/// 单字写入页缓冲（16px 高，按字宽 8/16 位图逐行置位；未知字形用 `?`）。
fn rr3_blit_glyph(
    pages: &mut [[u8; RR3_OLED_PAGE_BYTES]; 8],
    x: usize,
    r: usize,
    ch: char,
    w: usize,
) {
    let glyph =
        crate::font16::rr3_font16_glyph(ch).or_else(|| crate::font16::rr3_font16_glyph('?'));
    let Some((gw, g)) = glyph else { return };
    let draw_w = (gw as usize).min(w);
    for row in 0..16usize {
        let y = r * 16 + row;
        let page = y / 8;
        let bit = y % 8;
        for col in 0..draw_w {
            let on = if gw == 8 {
                (g[row] >> (7 - col)) & 1 == 1
            } else {
                let b = if col < 8 { g[row * 2] } else { g[row * 2 + 1] };
                (b >> (7 - (col % 8))) & 1 == 1
            };
            if on {
                pages[page][x + col] |= 1 << bit;
            }
        }
    }
}

/// 页地址命令（页寻址模式三字节：页号 + 列低/高四位清零；每次整页从确定性起点写）。
pub fn rr3_page_cmd(page: u8) -> [u8; 3] {
    [0xB0 | page, 0x00, 0x10]
}

/// 初始化命令序（面板数据手册标准序；`contrast` 由策略面按当前档传入）。
pub fn rr3_init_commands(contrast: u8) -> [u8; 25] {
    [
        0xAE, // display off
        0xD5, 0x80, // clock div
        0xA8, 0x3F, // multiplex 64
        0xD3, 0x00, // display offset
        0x40, // start line 0
        0x8D, 0x14, // charge pump on
        0x20, 0x02, // page addressing mode
        0xA1, // segment remap
        0xC8, // COM scan dec
        0xDA, 0x12, // COM pins
        0x81, contrast, // contrast
        0xD9, 0xF1, // precharge
        0xDB, 0x40, // VCOM detect
        0xA4, // resume from RAM
        0xA6, // normal display
        0xAF, // display on
    ]
}

/// 亮度命令（`0x81` + 档值）。
pub fn rr3_contrast_command(level: u8) -> [u8; 2] {
    [0x81, level]
}

/// 文本 3 行 + 角度行排版（纯计算）：非可见 ASCII 一律折空格后按 `cols` 列硬切，
/// 最后一行为固定角度行（`P:ddd T:ddd`）。不劈多字节字符（先按 char 过滤再切）。
pub fn rr3_oled_lines(
    text: &str,
    pan_deg: u32,
    tilt_deg: u32,
    rows: usize,
    cols: usize,
) -> Vec<Vec<u8>> {
    let ascii: Vec<u8> = rr3_oled_ascii(text);
    let mut lines: Vec<Vec<u8>> = Vec::with_capacity(rows);
    for row in 0..rows.saturating_sub(1) {
        lines.push(rr3_oled_row(&ascii, row, cols));
    }
    lines.push(format!("P:{pan_deg:03} T:{tilt_deg:03}").into_bytes());
    lines
}

/// 单行切列：起点越界给空行（行数不足时补空行，超出 `cols` 硬截断）。
fn rr3_oled_row(ascii: &[u8], row: usize, cols: usize) -> Vec<u8> {
    let start = row * cols;
    if start < ascii.len() {
        ascii[start..(start + cols).min(ascii.len())].to_vec()
    } else {
        Vec::new()
    }
}

/// 可见 ASCII 折字节，其余一律空格（先按 char 过滤，不劈多字节字符）。
fn rr3_oled_ascii(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| {
            if (0x20..=0x7E).contains(&(c as u32)) {
                c as u8
            } else {
                b' '
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_fail_closed() {
        assert_eq!(rr3_glyph(b' '), [0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(rr3_glyph(b'A'), [0x7E, 0x11, 0x11, 0x11, 0x7E]);
        // 表外字节（含控制符与高位）一律空格字形，不越界
        assert_eq!(rr3_glyph(0x01), rr3_glyph(b' '));
        assert_eq!(rr3_glyph(0xC8), rr3_glyph(b' '));
        assert_eq!(rr3_glyph(b'~'), RR3_FONT5X7[94]);
    }

    #[test]
    fn text_rej_row_glyph() {
        assert_eq!(
            rr3_text_page(4, b"X", 4, 21).unwrap_err(),
            "文本行号越界: 4"
        );
        let page = rr3_text_page(0, b"A", 4, 21).expect("行内");
        assert_eq!(&page[0..6], &[0x7E, 0x11, 0x11, 0x11, 0x7E, 0x00]);
        assert!(page[6..].iter().all(|&b| b == 0));
        // 每行字符数上限（21 列）硬截断：22 字符只落前 21 个
        let full = rr3_text_page(0, &[b'A'; 22], 4, 21).expect("行内");
        assert_eq!(full[20 * 6], 0x7E);
        assert!(full[21 * 6..].iter().all(|&b| b == 0));
    }

    #[test]
    fn frame_scale_mapping() {
        let mut frame = [0u8; 8];
        frame[0] = 0x80; // 页 0 源行最左像素（bit7）
        let pages = rr3_frame_pages(&frame);
        // 列 32..40 全亮（一个源像素铺 8 列），两侧留白
        assert!(pages[0][32..40].iter().all(|&b| b == 0xFF));
        assert!(pages[0][..32].iter().all(|&b| b == 0));
        assert!(pages[0][96..].iter().all(|&b| b == 0));
        assert!(pages[0][40..96].iter().all(|&b| b == 0));
        // 其余页源字节为零 → 全零
        for (p, page) in pages.iter().enumerate().skip(1) {
            assert!(page.iter().all(|&b| b == 0), "页 {p} 应全零");
        }
    }

    #[test]
    fn init_command_shapes() {
        let cmds = rr3_init_commands(0x4F);
        assert_eq!(cmds.len(), 25);
        assert_eq!(cmds[16], 0x81, "亮度命令前导");
        assert_eq!(cmds[17], 0x4F, "亮档次位置");
        assert_eq!(cmds[24], 0xAF, "末字节 display on");
        assert_eq!(rr3_contrast_command(0x2F), [0x81, 0x2F]);
        assert_eq!(rr3_page_cmd(3), [0xB3, 0x00, 0x10]);
    }

    #[test]
    fn text16_chinese_fullscreen() {
        let pages = rr3_text_pages16("你好", 4);
        assert!(pages[0].iter().any(|&b| b != 0), "第一行汉字落在页 0");
        assert!(pages[1].iter().any(|&b| b != 0), "第一行汉字落在页 1");
        assert!(pages[2..].iter().all(|p| p.iter().all(|&b| b == 0)));
        // 8 个全宽汉字占满一行（128px），第 9 个折到第二行（页 2/3）
        let pages = rr3_text_pages16("一二三四五六七八九", 4);
        assert!(pages[2].iter().any(|&b| b != 0));
        let pages = rr3_text_pages16("一二三四五六七八九", 1);
        assert!(pages[2..].iter().all(|p| p.iter().all(|&b| b == 0)));
    }

    #[test]
    fn text16_newline_and_unknown() {
        let pages = rr3_text_pages16("A\n中", 4);
        assert!(pages[0].iter().any(|&b| b != 0));
        assert!(pages[2].iter().any(|&b| b != 0), "换行后到第二行");
        let _ = rr3_text_pages16("😀\x01X", 4);
    }

    #[test]
    fn oled_wrap_angle_row() {
        let rows = rr3_oled_lines("0123456789ABCDEFGHIJKLMNOPQRST", 90, 80, 4, 21);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], b"0123456789ABCDEFGHIJK");
        assert_eq!(rows[1], b"LMNOPQRST");
        assert!(rows[2].is_empty());
        assert_eq!(rows[3], b"P:090 T:080");
        // 非 ASCII 折空格，不劈字符
        let zh = rr3_oled_lines("中A", 0, 0, 4, 21);
        assert_eq!(zh[0], b" A");
    }
}
