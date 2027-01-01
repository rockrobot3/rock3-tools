// SPDX-License-Identifier: Apache-2.0
//! playout 单测（自同名内联模块原样迁出，判据不变）：估算误差百分比的安全
//! 取整（向下、零分母、对称差）。

use super::*;

#[test]
fn err_pct_safe_down() {
    assert_eq!(err_pct(1000, 1000), 0);
    assert_eq!(err_pct(1000, 1050), 5);
    assert_eq!(err_pct(1000, 950), 5);
    assert_eq!(err_pct(0, 123), 0);
}

/// 写失败态：生产者必须看到 abort（立刻退出），播放线程不得再走 Done 重复计账。
#[test]
fn failed_releases_producer() {
    let mut st = Rr3PlayState::new();
    st.running = true;
    st.end = true;
    st.bytes.extend([0u8; 8]);
    st.failed();
    assert!(!st.running, "写失败后不得继续按运行态取数");
    assert!(st.abort && st.end, "生产者必须能看到 abort/end");
    assert!(st.bytes.is_empty(), "失败后环必须清空");
}

/// 等位超时只报忙：不得 abort/清环/改写上一条流的账。
#[test]
fn busy_claim_keeps_stream() {
    let state = Mutex::new(Rr3PlayState::new());
    {
        let mut st = state.lock().unwrap();
        st.alive = true;
        st.running = true;
        st.end = true;
        st.want_ms = 123;
        st.src_bytes = 8;
        st.bytes.extend([7u8; 8]);
    }
    assert_eq!(
        rr3_play_claim(&state, 0).unwrap_err(),
        "播放面忙（上一条流未播完）"
    );
    let st = state.lock().unwrap();
    assert!(
        st.running && st.end && !st.abort,
        "等位失败不得改写上一条流"
    );
    assert_eq!(st.bytes.len(), 8, "上一条流环内容必须原样保留");
    assert_eq!((st.want_ms, st.src_bytes), (123, 8));
}

/// 开流失败（未存活）不得 abort 播放面：整段失败路径只在开流成功后中止本条流。
#[cfg(feature = "cloud")]
#[test]
fn begin_fail_no_abort() {
    let state = Arc::new(Mutex::new(Rr3PlayState::new()));
    *PLAY_SLOT.lock().unwrap() = Some(Arc::clone(&state));
    let rc = rr3_play_stream(&[0u8; 1280]);
    *PLAY_SLOT.lock().unwrap() = None;
    assert_eq!(rc, Err("播放线程未存活"));
    let st = state.lock().unwrap();
    assert!(
        !st.abort && !st.end && !st.running,
        "开流失败不得 abort/改写播放面"
    );
}
