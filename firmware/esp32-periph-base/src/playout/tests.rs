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
