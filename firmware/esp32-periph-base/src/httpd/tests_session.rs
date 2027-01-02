// SPDX-License-Identifier: Apache-2.0
//! 板侧会话/CSRF/审计/限速纯逻辑单测（R4-e）。

use super::audit::{rr3_route_event, Rr3AuditRing, RR3_AUDIT_MAX};
use super::session::{
    rr3_cookie_sid, rr3_csrf_ok, rr3_sess_find, rr3_sess_new, Rr3SessStore, RR3_SESS_TTL_SECS,
};
use super::{rr3_route_lookup, Rr3AuthLimiter, Rr3AuthRes, RR3_AUTH_FAIL_MAX, RR3_AUTH_WIN_SECS};

#[test]
fn limiter_lock_blocks_correct_token() {
    let mut lim = Rr3AuthLimiter::new();
    for _ in 0..RR3_AUTH_FAIL_MAX {
        let _ = lim.rr3_check(false, 500);
    }
    assert_eq!(
        lim.rr3_check(true, 500),
        Rr3AuthRes::Locked,
        "锁定期间正确令牌不绕过"
    );
    assert_eq!(
        lim.rr3_check(true, 500 + RR3_AUTH_WIN_SECS),
        Rr3AuthRes::Ok,
        "窗口过期后放行并清零"
    );
}

#[test]
fn session_add_find_drop_ttl() {
    let mut st = Rr3SessStore::new();
    st.rr3_add("a".repeat(32), "c".repeat(16), 100);
    let sid = "a".repeat(32);
    let s = st.rr3_find(&sid, 100).expect("刚建会话可查");
    assert_eq!(s.csrf, "c".repeat(16));
    assert!(
        st.rr3_find(&sid, 100 + RR3_SESS_TTL_SECS).is_none(),
        "过期即失效"
    );
    assert!(st.rr3_drop(&sid));
    assert!(!st.rr3_drop(&sid));
}

#[test]
fn new_session_ids_match_cookie_contract() {
    let vals = [
        0x1111_1111u32,
        0x2222_2222,
        0x3333_3333,
        0x4444_4444,
        0x5555_5555,
        0x6666_6666,
    ];
    let mut it = vals.into_iter();
    let s = rr3_sess_new(10_000, || it.next().expect("rng 供 6 字"));
    assert_eq!(s.sid.len(), 32, "SID 必须为 32 hex 才能被 Cookie 解析");
    assert!(s.sid.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(s.csrf.len(), 16);
    assert_eq!(
        rr3_cookie_sid(&format!("rr3_board_sid={}", s.sid)).as_deref(),
        Some(s.sid.as_str()),
        "新建会话的 SID 必须通过 Cookie 契约解析"
    );
    assert!(rr3_sess_find(&s.sid, 10_000).is_some(), "新会话可查到");
}

#[test]
fn session_ring_bounded() {
    let mut st = Rr3SessStore::new();
    for i in 0..5u8 {
        let sid = format!("{:032x}", i + 1);
        st.rr3_add(sid, format!("{:016x}", i + 1), 10);
    }
    assert!(
        st.rr3_find(&format!("{:032x}", 1), 10).is_none(),
        "第 5 条覆盖最旧槽"
    );
    assert!(st.rr3_find(&format!("{:032x}", 5), 10).is_some());
}

#[test]
fn cookie_and_csrf_rules() {
    let sid = "0123456789abcdef0123456789abcdef";
    assert_eq!(
        rr3_cookie_sid(&format!("a=1; rr3_board_sid={sid}; b=2")).as_deref(),
        Some(sid)
    );
    assert!(rr3_cookie_sid("rr3_board_sid=short").is_none());
    assert!(rr3_cookie_sid("other=1").is_none());
    assert!(rr3_csrf_ok("tok", Some("tok")));
    assert!(!rr3_csrf_ok("tok", Some("")));
    assert!(!rr3_csrf_ok("tok", None));
    assert!(!rr3_csrf_ok("tok", Some("bad")));
}

#[test]
fn audit_ring_order_and_cap() {
    let mut ring = Rr3AuditRing::new();
    for i in 0..(RR3_AUDIT_MAX as u64 + 2) {
        ring.rr3_push(100 + i, rr3_route_event("/api/board/wifi"), i % 2 == 0);
    }
    let rows = ring.rr3_rows();
    assert_eq!(rows.len(), RR3_AUDIT_MAX);
    assert_eq!(rows[0].seq, 3, "环满覆盖最旧两条");
    assert_eq!(rows.last().unwrap().seq, RR3_AUDIT_MAX as u64 + 2);
    let v: serde_json::Value = serde_json::from_str(&ring.rr3_json()).unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), RR3_AUDIT_MAX);
    assert_eq!(rr3_route_event("/api/board/auth/login"), "board.auth.login");
    assert_eq!(rr3_route_event("/api/board/reboot"), "board.reboot");
    assert_eq!(rr3_route_event("/api/board/servo"), "board.servo");
    assert_eq!(rr3_route_event("/api/board/face"), "board.face");
    assert_eq!(rr3_route_event("/api/board/gateway"), "board.gateway");
    assert_eq!(rr3_route_event("/api/board/unknown"), "board.post");
}

#[test]
fn session_routes_registered() {
    assert!(rr3_route_lookup("GET", "/app.js").is_some());
    assert!(rr3_route_lookup("GET", "/app.css").is_some());
    assert!(rr3_route_lookup("GET", "/api/board/auth/status").is_some());
    assert!(rr3_route_lookup("POST", "/api/board/auth/login").is_some());
    assert!(rr3_route_lookup("POST", "/api/board/auth/logout").is_some());
    assert!(rr3_route_lookup("GET", "/api/board/audit").is_some());
    assert!(rr3_route_lookup("GET", "/api/board/auth/login").is_none());
    assert!(rr3_route_lookup("POST", "/api/board/audit").is_none());
}
