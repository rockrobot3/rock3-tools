// SPDX-License-Identifier: Apache-2.0
//! 板侧审计环（R4-e）：固定 12 条有界环形账，记录登录/注销与动作写口结果
//! （事件名与 panel-catalog board audit 声明同源），`GET /api/board/audit` 只读
//! 回放；不存令牌、不存请求体（零回显契约）。

use std::sync::Mutex;

/// 审计环容量（固定数组，无堆增长）。
pub(crate) const RR3_AUDIT_MAX: usize = 12;

/// 单条审计项。
#[derive(Debug, Clone)]
pub(crate) struct Rr3AuditItem {
    pub(crate) seq: u64,
    pub(crate) ts: u64,
    pub(crate) event: &'static str,
    pub(crate) ok: bool,
}

/// 有界审计环（纯逻辑，时间由调用方注入）。
#[derive(Debug)]
pub(crate) struct Rr3AuditRing {
    items: [Option<Rr3AuditItem>; RR3_AUDIT_MAX],
    seq: u64,
    head: usize,
}

impl Rr3AuditRing {
    pub(crate) const fn new() -> Self {
        Self {
            items: [
                None, None, None, None, None, None, None, None, None, None, None, None,
            ],
            seq: 0,
            head: 0,
        }
    }

    /// 追加一条：覆盖最旧（环形）。
    pub(crate) fn rr3_push(&mut self, ts: u64, event: &'static str, ok: bool) {
        self.seq = self.seq.saturating_add(1);
        self.items[self.head] = Some(Rr3AuditItem {
            seq: self.seq,
            ts,
            event,
            ok,
        });
        self.head = (self.head + 1) % RR3_AUDIT_MAX;
    }

    /// 按时间顺序回放（旧 → 新）。
    pub(crate) fn rr3_rows(&self) -> Vec<&Rr3AuditItem> {
        let mut out = Vec::with_capacity(RR3_AUDIT_MAX);
        for i in 0..RR3_AUDIT_MAX {
            let idx = (self.head + i) % RR3_AUDIT_MAX;
            if let Some(it) = self.items[idx].as_ref() {
                out.push(it);
            }
        }
        out
    }

    /// 回放 JSON：`{"items":[{seq,ts,event,ok}]}`。
    pub(crate) fn rr3_json(&self) -> String {
        let rows: Vec<_> = self
            .rr3_rows()
            .into_iter()
            .map(|it| {
                serde_json::json!({
                    "seq": it.seq,
                    "ts": it.ts,
                    "event": it.event,
                    "ok": it.ok,
                })
            })
            .collect();
        serde_json::json!({ "items": rows }).to_string()
    }
}

static RR3_AUDIT: Mutex<Rr3AuditRing> = Mutex::new(Rr3AuditRing::new());

/// 路由 → 审计事件名（与 catalog audit 字段逐字一致；扁平对表，避免长 match）。
pub(crate) fn rr3_route_event(path: &str) -> &'static str {
    const PAIRS: [&str; 26] = [
        "/api/board/wifi",
        "board.wifi",
        "/api/board/reboot",
        "board.reboot",
        "/api/board/oled",
        "board.oled",
        "/api/board/servo",
        "board.servo",
        "/api/board/face",
        "board.face",
        "/api/board/play",
        "board.play",
        "/api/board/cloud",
        "board.cloud",
        "/api/board/say",
        "board.say",
        "/api/board/stop",
        "board.stop",
        "/api/board/dialog",
        "board.dialog",
        "/api/board/auth/login",
        "board.auth.login",
        "/api/board/auth/logout",
        "board.auth.logout",
        "/api/board/gateway",
        "board.gateway",
    ];
    for kv in PAIRS.chunks_exact(2) {
        if kv[0] == path {
            return kv[1];
        }
    }
    "board.post"
}

/// 记一条审计（单调秒由 `state::now_ms` 换算）。
pub(crate) fn rr3_audit_push(event: &'static str, ok: bool) {
    let ts = crate::state::now_ms() / 1000;
    let mut ring = RR3_AUDIT.lock().unwrap_or_else(|e| e.into_inner());
    ring.rr3_push(ts, event, ok);
}

/// 审计环 JSON（读口 handler 用）。
pub(crate) fn rr3_audit_json() -> String {
    let ring = RR3_AUDIT.lock().unwrap_or_else(|e| e.into_inner());
    ring.rr3_json()
}
