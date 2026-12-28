// SPDX-License-Identifier: Apache-2.0
//! 板侧 HTTP 鉴权单点（N-30 批1831 收口）：恒时令牌比较、失败短锁（5 次/60s）
//! 与令牌来源解析（`X-RR3-Token` 头 / JSON body `token` 字段）；读口与写口统一
//! 经 [`rr3_auth_check`] 裁决，处理器只按 [`Rr3AuthRes`] 映射 401/429。
//!
//! 恒时比较：按**期望令牌长度**满跑循环（输入超短以 0 补齐），长度差并入累加，
//! 无早退——不给逐字节计时侧信道。

use std::sync::Mutex;

use super::RR3_BOARD_ADMIN_TOKEN;

/// 失败锁定阈值（窗口内错令牌达此次数即 429）。
pub(crate) const RR3_AUTH_FAIL_MAX: u32 = 5;
/// 失败计数窗口（秒）：首败起算，过期清零重计。
pub(crate) const RR3_AUTH_WIN_SECS: u64 = 60;

/// 鉴权裁决（处理器映射：Ok 放行 / Deny 401 / Locked 429）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rr3AuthRes {
    Ok,
    Deny,
    Locked,
}

/// 恒时令牌比较（secret 为期望值；循环长度只取决于 secret，无早退）。
pub(crate) fn rr3_ct_eq(secret: &str, given: &str) -> bool {
    let (s, g) = (secret.as_bytes(), given.as_bytes());
    let mut diff = u8::from(s.len() != g.len());
    for (i, &sb) in s.iter().enumerate() {
        let gb = g.get(i).copied().unwrap_or(0);
        diff |= sb ^ gb;
    }
    diff == 0
}

/// body JSON 的 `token` 字段（非 JSON/缺字段/非串 → None）。
pub(crate) fn rr3_body_token(body: &[u8]) -> Option<String> {
    let v = serde_json::from_slice::<serde_json::Value>(body).ok()?;
    v.get("token")?.as_str().map(str::to_string)
}

/// 失败计数与短锁（纯逻辑，`now` 秒由调用方注入，单测可钉）。
#[derive(Debug)]
pub(crate) struct Rr3AuthLimiter {
    fails: u32,
    since: u64,
}

impl Rr3AuthLimiter {
    pub(crate) const fn new() -> Self {
        Self { fails: 0, since: 0 }
    }

    fn rr3_locked(&self, now: u64) -> bool {
        self.fails >= RR3_AUTH_FAIL_MAX && now < self.since.saturating_add(RR3_AUTH_WIN_SECS)
    }

    /// 一次鉴权裁决（R4-e）：先判锁定（正确令牌不绕过锁定）；未锁时正确令牌
    /// 清零放行，错令牌计数，达阈值即 429。
    pub(crate) fn rr3_check(&mut self, token_ok: bool, now: u64) -> Rr3AuthRes {
        if self.rr3_locked(now) {
            return Rr3AuthRes::Locked;
        }
        if token_ok {
            self.fails = 0;
            self.since = 0;
            return Rr3AuthRes::Ok;
        }
        if self.fails == 0 || now >= self.since.saturating_add(RR3_AUTH_WIN_SECS) {
            self.since = now;
            self.fails = 0;
        }
        self.fails += 1;
        if self.fails >= RR3_AUTH_FAIL_MAX {
            Rr3AuthRes::Locked
        } else {
            Rr3AuthRes::Deny
        }
    }
}

static RR3_AUTH_LIMITER: Mutex<Rr3AuthLimiter> = Mutex::new(Rr3AuthLimiter::new());

/// 统一鉴权入口：`token` 来自请求头或 body（调用方按端点取源），恒时比较后过限速。
pub(crate) fn rr3_auth_check(token: Option<&str>, now: u64) -> Rr3AuthRes {
    let ok = token.is_some_and(|t| rr3_ct_eq(RR3_BOARD_ADMIN_TOKEN, t));
    let mut lim = RR3_AUTH_LIMITER.lock().unwrap_or_else(|e| e.into_inner());
    lim.rr3_check(ok, now)
}
