// SPDX-License-Identifier: Apache-2.0
//! 板侧会话与 CSRF 纯逻辑（R4-e）：令牌登录换 HttpOnly 会话（有界 4 槽、TTL
//! 1800s、单会话 32 hex sid + 16 hex csrf），写口会话鉴权另验 `X-RR3-CSRF`；
//! 存储为内存静态单点，不落 NVS/磁盘，重启即失效。

use std::sync::Mutex;

/// 会话槽上限（低内存板：固定数组，无堆分配）。
pub(crate) const RR3_SESS_MAX: usize = 4;
/// 会话有效期（秒）：到期即失效，须重新令牌登录。
pub(crate) const RR3_SESS_TTL_SECS: u64 = 1800;

/// 单条会话（sid/csrf 为小写 hex 串）。
#[derive(Debug, Clone)]
pub(crate) struct Rr3Sess {
    pub(crate) sid: String,
    pub(crate) csrf: String,
    pub(crate) expires: u64,
}

/// 有界会话表（纯逻辑，`now` 由调用方注入，单测可钉）。
#[derive(Debug)]
pub(crate) struct Rr3SessStore {
    slots: [Option<Rr3Sess>; RR3_SESS_MAX],
    next: usize,
}

impl Rr3SessStore {
    pub(crate) const fn new() -> Self {
        Self {
            slots: [None, None, None, None],
            next: 0,
        }
    }

    fn rr3_prune(&mut self, now: u64) {
        for s in self.slots.iter_mut() {
            if s.as_ref().is_some_and(|x| x.expires <= now) {
                *s = None;
            }
        }
    }

    /// 新建会话：先清过期槽；满则按轮转覆盖最旧槽（有界，不涨堆）。
    pub(crate) fn rr3_add(&mut self, sid: String, csrf: String, now: u64) {
        self.rr3_prune(now);
        let free = self.slots.iter().position(Option::is_none);
        let slot = match free {
            Some(i) => i,
            None => {
                let i = self.next % RR3_SESS_MAX;
                self.next = self.next.wrapping_add(1);
                i
            }
        };
        self.slots[slot] = Some(Rr3Sess {
            sid,
            csrf,
            expires: now.saturating_add(RR3_SESS_TTL_SECS),
        });
    }

    /// 查有效会话（过期返回 None 并顺带清槽）。
    pub(crate) fn rr3_find(&mut self, sid: &str, now: u64) -> Option<Rr3Sess> {
        self.rr3_prune(now);
        self.slots
            .iter()
            .flatten()
            .find(|s| crate::httpd::rr3_ct_eq(&s.sid, sid))
            .cloned()
    }

    /// 注销：按 sid 删除；返回是否命中。
    pub(crate) fn rr3_drop(&mut self, sid: &str) -> bool {
        let mut hit = false;
        for s in self.slots.iter_mut() {
            if s.as_ref()
                .is_some_and(|x| crate::httpd::rr3_ct_eq(&x.sid, sid))
            {
                *s = None;
                hit = true;
            }
        }
        hit
    }
}

static RR3_SESS: Mutex<Rr3SessStore> = Mutex::new(Rr3SessStore::new());

/// 令牌登录成功后建会话：从硬件 RNG 取 6 个字，4 个拼 32 hex sid、2 个拼 16 hex
/// csrf（两段互不派生，避免 sid 泄露 csrf 熵）。`rr3_cookie_sid` 只收 32 hex，
/// SID 长度必须与 Cookie 契约保持一致。
pub(crate) fn rr3_sess_new(now: u64, mut rng: impl FnMut() -> u32) -> Rr3Sess {
    let r1 = rng();
    let r2 = rng();
    let r3 = rng();
    let r4 = rng();
    let c1 = rng();
    let c2 = rng();
    let sid = format!("{r1:08x}{r2:08x}{r3:08x}{r4:08x}");
    let csrf = format!("{c1:08x}{c2:08x}");
    let mut st = RR3_SESS.lock().unwrap_or_else(|e| e.into_inner());
    st.rr3_add(sid.clone(), csrf.clone(), now);
    let expires = now.saturating_add(RR3_SESS_TTL_SECS);
    Rr3Sess { sid, csrf, expires }
}

/// 按 sid 查有效会话。
pub(crate) fn rr3_sess_find(sid: &str, now: u64) -> Option<Rr3Sess> {
    let mut st = RR3_SESS.lock().unwrap_or_else(|e| e.into_inner());
    st.rr3_find(sid, now)
}

/// 注销会话。
pub(crate) fn rr3_sess_drop(sid: &str) -> bool {
    let mut st = RR3_SESS.lock().unwrap_or_else(|e| e.into_inner());
    st.rr3_drop(sid)
}

/// Cookie 头取 `rr3_board_sid`（严格 32 位小写 hex；其余忽略）。
pub(crate) fn rr3_cookie_sid(header: &str) -> Option<String> {
    for part in header.split(';') {
        let kv = part.trim();
        if let Some(v) = kv.strip_prefix("rr3_board_sid=") {
            let ok = v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit());
            if ok {
                return Some(v.to_ascii_lowercase());
            }
        }
    }
    None
}

/// 会话写口 CSRF 校验（恒时比较；空串恒拒）。
pub(crate) fn rr3_csrf_ok(want: &str, got: Option<&str>) -> bool {
    got.is_some_and(|g| !g.is_empty() && crate::httpd::rr3_ct_eq(want, g))
}
