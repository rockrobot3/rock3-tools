// SPDX-License-Identifier: Apache-2.0
//! 行面命令解析与视图应答。

use std::str::SplitWhitespace;

use crate::app::Board;
use crate::args::parse_deg;
use crate::board::{OLED_COLS, OLED_ROWS};
use crate::servo::Axis;

/// 运动类不支持项词表（词 → 点名文案；表外按 AUDIO 兜底，与旧 match 逐字同）。
const RR3_LINE_UNSUPPORTED: [(&str, &str); 3] = [
    (
        "WANDER",
        "WANDER 不支持（T3 档无自主扫摆；INFO 恒报 wander=off）",
    ),
    ("SCAN", "SCAN 不支持（用 PAN/TILT/SERVO 逐点）"),
    ("AUDIO", "AUDIO 不支持（T3 档明确不做语音/DoA）"),
];

/// OLED 文本上限判据：按字符计数（与 `oled_codec` 逐字符折字节的布局口径同源，
/// 多字节字符不因字节数被误拒）。
fn oled_text_ok(rest: &str) -> bool {
    rest.chars().count() <= OLED_COLS * (OLED_ROWS - 1)
}

/// 运动类不支持项的点名文案（表驱动，零分支）。
fn rr3_line_unsupported(head: &str) -> String {
    RR3_LINE_UNSUPPORTED
        .iter()
        .find(|(k, _)| *k == head)
        .map_or(RR3_LINE_UNSUPPORTED[2].1, |(_, m)| *m)
        .to_string()
}

impl Board {
    pub(crate) fn line_round(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let mut parts = line.split_whitespace();
        let head = parts.next().unwrap_or("");
        let result = match head {
            "PAN" | "TILT" | "SERVO" | "WANDER" | "SCAN" | "AUDIO" => {
                self.cmd_motion(head, &mut parts)
            }
            _ => self.cmd_view(line, head, &mut parts),
        };
        match result {
            Ok(s) => self.reply(&s),
            Err(e) => self.reply(&format!("ERR {e}")),
        }
    }

    /// 运动类命令（定位/云台/明确不支持项）：pan/tilt 共用一条轴臂。
    fn cmd_motion(
        &mut self,
        head: &str,
        parts: &mut SplitWhitespace<'_>,
    ) -> Result<String, String> {
        if head == "PAN" {
            return self.axis_deg(Axis::Pan, "pan", parts.next());
        }
        if head == "TILT" {
            return self.axis_deg(Axis::Tilt, "tilt", parts.next());
        }
        if head == "SERVO" {
            return self.servo_pair(parse_deg(parts.next()), parse_deg(parts.next()));
        }
        Err(rr3_line_unsupported(head))
    }

    /// 展示/查询类命令（帮助/信息/轨压/文本/表情）。
    fn cmd_view(
        &mut self,
        line: &str,
        head: &str,
        parts: &mut SplitWhitespace<'_>,
    ) -> Result<String, String> {
        match head {
            "HELP" => Ok("CMDS: OLED <text> | FACE <expr> | PAN <deg> | TILT <deg> | SERVO <pan> <tilt> | RAIL | INFO | HELP".into()),
            "INFO" => Ok(self.info_line()),
            "RAIL" => self.sample_rail().map(|(mv, raw)| {
                format!("OK rail={mv}mV raw={raw} tier={}", self.state.rail_tier.name())
            }),
            "OLED" => self.oled_text(line[head.len()..].trim_start()),
            "FACE" => self.face_expr(parts.next()),
            other => Err(format!("unknown cmd \"{other}\"")),
        }
    }

    /// OLED 文本臂：非空 + 长度上限（行数×列数），设置后重绘。
    fn oled_text(&mut self, rest: &str) -> Result<String, String> {
        if rest.is_empty() {
            Err("OLED 缺文本参数".into())
        } else if !oled_text_ok(rest) {
            Err(format!(
                "OLED 文本超长（≤{} 字符 = {} 行 × {} 列）",
                OLED_COLS * (OLED_ROWS - 1),
                OLED_ROWS - 1,
                OLED_COLS
            ))
        } else {
            self.state.last_text = rest.to_string();
            self.state.frame_mode = false;
            self.state.expr_mode = false;
            self.redraw_text();
            Ok(format!("OK oled \"{rest}\""))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 文本上限按字符计数：满格（行数×列数）可收，多一字拒，多字节字符按 1 字符计。
    #[test]
    fn oled_limit_counts_chars() {
        let max = OLED_COLS * (OLED_ROWS - 1);
        assert!(oled_text_ok(&"a".repeat(max)));
        assert!(!oled_text_ok(&"a".repeat(max + 1)));
        let cjk = "汉".repeat(max);
        assert!(cjk.len() > max, "多字节文本字节数超限但字符数未超");
        assert!(oled_text_ok(&cjk));
        assert!(!oled_text_ok(&"汉".repeat(max + 1)));
    }
}
