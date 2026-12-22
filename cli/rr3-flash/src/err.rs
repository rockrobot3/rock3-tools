// SPDX-License-Identifier: Apache-2.0
//! 稳定退出码与结构化错误（S42-1）：错误必须带 code/message/hint。

pub const RR3_OK: i32 = 0;
pub const RR3_USAGE: i32 = 2;
pub const RR3_MANIFEST: i32 = 3;
pub const RR3_INTEGRITY: i32 = 4;
pub const RR3_TARGET: i32 = 5;
pub const RR3_FLASH: i32 = 6;
pub const RR3_VERIFY_BOOT: i32 = 7;
pub const RR3_PERMISSION: i32 = 8;
pub const RR3_UNSUPPORTED: i32 = 9;

#[derive(Debug, Clone)]
pub struct Rr3Err {
    pub code: i32,
    pub msg: String,
    pub hint: String,
}

pub fn rr3_err(code: i32, msg: impl Into<String>, hint: impl Into<String>) -> Rr3Err {
    Rr3Err {
        code,
        msg: msg.into(),
        hint: hint.into(),
    }
}

impl Rr3Err {
    pub fn rr3_show(&self, json: bool) {
        if json {
            let v = serde_json::json!({
                "ok": false,
                "exit_code": self.code,
                "error": {"code": self.code, "message": self.msg, "hint": self.hint},
            });
            println!("{v}");
        } else {
            eprintln!(
                "rr3-flash[退出码 {}]: {}\n提示: {}",
                self.code, self.msg, self.hint
            );
        }
    }
}
