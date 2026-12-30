// SPDX-License-Identifier: Apache-2.0
//! 控制写口 JSON body 解析纯函数（自 `httpd.rs` 拆出）：OLED 全屏文字/状态屏、
//! 表情白名单、云台舵机行程门；fail-closed 点名，供单测直接钉形状。

/// OLED 写口解析结果：全屏文本或独立状态屏 + 是否保持。
/// `mode="text"`（缺省，需 text）/ `mode="status"`（角度状态屏，无需 text）；
/// 文本支持中文/ASCII 混排（4 行 × 16px，≤64 字符 / ≤192 UTF-8 字节，含换行）。
pub(crate) struct Rr3OledWrite {
    pub(crate) text: String,
    pub(crate) status: bool,
    pub(crate) hold: bool,
}

const RR3_OLED_TEXT_MAX_CHARS: usize = 64;
const RR3_OLED_TEXT_MAX_BYTES: usize = 192;

fn rr3_oled_text_ok(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= RR3_OLED_TEXT_MAX_BYTES
        && text.chars().count() <= RR3_OLED_TEXT_MAX_CHARS
        && !text.chars().any(|c| c.is_control() && c != '\n')
}

pub(crate) fn rr3_oled_body(body: &[u8]) -> Result<Rr3OledWrite, &'static str> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let mode = match v.get("mode") {
        None => "text",
        Some(serde_json::Value::String(s)) => s.as_str(),
        Some(_) => return Err("mode 非串"),
    };
    let hold = match v.get("hold") {
        None => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(_) => return Err("hold 非布尔"),
    };
    match mode {
        "text" => {
            let text = v
                .get("text")
                .and_then(serde_json::Value::as_str)
                .ok_or("text 字段缺席或非串")?;
            let true = rr3_oled_text_ok(text) else {
                return Err("text 空或超 64 字/192B 或含控制字符");
            };
            Ok(Rr3OledWrite {
                text: text.to_string(),
                status: false,
                hold,
            })
        }
        "status" => Ok(Rr3OledWrite {
            text: String::new(),
            status: true,
            hold,
        }),
        _ => Err("mode 仅支持 text/status"),
    }
}

/// 表情触发写口：expression 必填且在白名单；hold_ms 可选（0..=60000，0=保持）。
pub(crate) struct Rr3FaceWrite {
    pub(crate) expression: String,
    pub(crate) hold_ms: u64,
}

pub(crate) fn rr3_face_body(body: &[u8]) -> Result<Rr3FaceWrite, &'static str> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let expression = v
        .get("expression")
        .and_then(serde_json::Value::as_str)
        .ok_or("expression 字段缺席或非串")?;
    if !crate::state::rr3_expr_known(expression) {
        return Err("expression 不在表情白名单");
    }
    let hold_ms = match v.get("hold_ms") {
        None => 0,
        Some(n) => n
            .as_u64()
            .ok_or("hold_ms 非无符号整数")
            .and_then(|x| (x <= 60_000).then_some(x).ok_or("hold_ms 超 60000"))?,
    };
    Ok(Rr3FaceWrite {
        expression: expression.to_string(),
        hold_ms,
    })
}

/// 舵机写口：pan/tilt 可选但至少一个，整数角度过轴行程门（与 PAN/TILT/SERVO 同校验）。
pub(crate) struct Rr3ServoWrite {
    pub(crate) pan: Option<u32>,
    pub(crate) tilt: Option<u32>,
}

pub(crate) fn rr3_servo_body(body: &[u8]) -> Result<Rr3ServoWrite, &'static str> {
    use crate::servo::{axis_check, Axis};
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let get = |k: &str| -> Result<Option<u32>, &'static str> {
        match v.get(k) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(x) => {
                let n = x.as_u64().ok_or("角度须为无符号整数")?;
                let d = u32::try_from(n).map_err(|_| "角度超整数上界")?;
                Ok(Some(d))
            }
        }
    };
    let pan = get("pan")?;
    let tilt = get("tilt")?;
    if pan.is_none() && tilt.is_none() {
        return Err("pan/tilt 至少给一个");
    }
    if let Some(p) = pan {
        axis_check(Axis::Pan, p).map_err(|_| "pan 超出行程")?;
    }
    if let Some(t) = tilt {
        axis_check(Axis::Tilt, t).map_err(|_| "tilt 超出行程")?;
    }
    Ok(Rr3ServoWrite { pan, tilt })
}
