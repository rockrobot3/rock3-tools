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
