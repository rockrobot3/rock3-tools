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
    pub(crate) cancel: bool,
}

const RR3_OLED_TEXT_MAX_CHARS: usize = 64;
const RR3_OLED_TEXT_MAX_BYTES: usize = 192;

fn rr3_oled_text_ok(text: &str) -> bool {
    let bad = text
        .chars()
        .any(|c| [c.is_control(), c != '\n'].iter().all(|x| *x));
    let checks = [
        !text.is_empty(),
        text.len() <= RR3_OLED_TEXT_MAX_BYTES,
        text.chars().count() <= RR3_OLED_TEXT_MAX_CHARS,
        !bad,
    ];
    checks.iter().all(|ok| *ok)
}

fn rr3_oled_mode(v: &serde_json::Value) -> Result<&str, &'static str> {
    let Some(x) = v.get("mode") else {
        return Ok("text");
    };
    x.as_str().ok_or("mode 非串")
}

fn rr3_oled_hold(v: &serde_json::Value) -> Result<bool, &'static str> {
    let Some(x) = v.get("hold") else {
        return Ok(false);
    };
    x.as_bool().ok_or("hold 非布尔")
}

fn rr3_oled_text(v: &serde_json::Value, needs: bool) -> Result<String, &'static str> {
    if !needs {
        return Ok(String::new());
    }
    let text = v
        .get("text")
        .and_then(serde_json::Value::as_str)
        .ok_or("text 字段缺席或非串")?;
    if !rr3_oled_text_ok(text) {
        return Err("text 空或超 64 字/192B 或含控制字符");
    }
    Ok(text.to_string())
}

pub(crate) fn rr3_oled_body(body: &[u8]) -> Result<Rr3OledWrite, &'static str> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let mode = rr3_oled_mode(&v)?;
    let hold = rr3_oled_hold(&v)?;
    let known = ["text", "status", "cancel"].contains(&mode);
    if !known {
        return Err("mode 仅支持 text/status/cancel");
    }
    let status = mode == "status";
    let cancel = mode == "cancel";
    let needs_text = [status, cancel].iter().all(|x| !*x);
    let out_hold = [hold, !cancel].iter().all(|x| *x);
    let text = rr3_oled_text(&v, needs_text)?;
    Ok(Rr3OledWrite {
        text,
        status,
        hold: out_hold,
        cancel,
    })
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
        None => 2500,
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

/// 舵机写口（用户逻辑角）：pan 60..120 中位 90；tilt -25..25（0=屏幕垂直，负值抬头，正值低头）。
/// `*_raw` 为落运行面作业队列的物理 raw 角，响应只回显逻辑角。
pub(crate) struct Rr3ServoWrite {
    pub(crate) pan: Option<i32>,
    pub(crate) tilt: Option<i32>,
    pub(crate) pan_raw: Option<u32>,
    pub(crate) tilt_raw: Option<u32>,
}

fn rr3_angle(v: &serde_json::Value, k: &str) -> Result<Option<i32>, &'static str> {
    match v.get(k) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(x) => {
            let n = x.as_i64().ok_or("角度须为整数")?;
            i32::try_from(n).map(Some).map_err(|_| "角度超整数上界")
        }
    }
}

fn rr3_raw(
    axis: crate::servo::Axis,
    deg: Option<i32>,
    bad: &'static str,
) -> Result<Option<u32>, &'static str> {
    match deg {
        Some(d) => crate::board::ui_to_raw(axis, d).map(Some).map_err(|_| bad),
        None => Ok(None),
    }
}

pub(crate) fn rr3_servo_body(body: &[u8]) -> Result<Rr3ServoWrite, &'static str> {
    use crate::servo::Axis;
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| "body 非 JSON")?;
    let pan = rr3_angle(&v, "pan")?;
    let tilt = rr3_angle(&v, "tilt")?;
    let none = [pan.is_none(), tilt.is_none()].iter().all(|x| *x);
    if none {
        return Err("pan/tilt 至少给一个");
    }
    let pan_raw = rr3_raw(Axis::Pan, pan, "pan 超出行程")?;
    let tilt_raw = rr3_raw(Axis::Tilt, tilt, "tilt 超出行程")?;
    Ok(Rr3ServoWrite {
        pan,
        tilt,
        pan_raw,
        tilt_raw,
    })
}
