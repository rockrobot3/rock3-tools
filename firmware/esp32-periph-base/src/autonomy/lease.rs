// SPDX-License-Identifier: Apache-2.0
//! 云调用心跳租约（N-34）：阻塞云调用登记在途计数，监督壳见租约在途自动续拍
//! dialog 心跳（不依赖每个阻塞点手动 beat）；计数由 RAII 守卫成对增减，早退与
//! panic 同样释放。纯原子逻辑，无 ESP 依赖，可经宿主 harness 独立验证。

use std::sync::atomic::{AtomicU32, Ordering};

static CLOUD_INFLIGHT: AtomicU32 = AtomicU32::new(0);

/// 登记一次云调用（调用方先判作业归属，非受监督作业不登记）。
#[cfg(any(feature = "cloud", test))]
pub(crate) fn rr3_lease_enter() {
    CLOUD_INFLIGHT.fetch_add(1, Ordering::AcqRel);
}

/// 清除一次云调用登记（与 enter 成对；守卫 Drop 调用）。
#[cfg(any(feature = "cloud", test))]
pub(crate) fn rr3_lease_exit() {
    CLOUD_INFLIGHT.fetch_sub(1, Ordering::AcqRel);
}

/// 是否有云调用租约在途（监督壳续拍判据）。
pub(crate) fn rr3_lease_busy() -> bool {
    CLOUD_INFLIGHT.load(Ordering::Acquire) > 0
}

/// 本拍心跳位图合并：租约在途时补入 dialog 位（`dialog_bit` 由任务表导出）。
pub(crate) fn rr3_beat_bits(raw: u8, busy: bool, dialog_bit: u8) -> u8 {
    if busy {
        raw | dialog_bit
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_counts_inflight() {
        assert!(!rr3_lease_busy());
        rr3_lease_enter();
        rr3_lease_enter();
        assert!(rr3_lease_busy(), "嵌套登记仍在途");
        rr3_lease_exit();
        assert!(rr3_lease_busy(), "尚余一笔未清");
        rr3_lease_exit();
        assert!(!rr3_lease_busy(), "成对清除后归零");
    }

    #[test]
    fn lease_renews_dialog_bit() {
        let dialog = 1 << 2;
        assert_eq!(rr3_beat_bits(0, false, dialog), 0, "无租约不补位");
        assert_eq!(
            rr3_beat_bits(0, true, dialog),
            dialog,
            "租约在途补 dialog 位"
        );
        assert_eq!(
            rr3_beat_bits(1 << 0, true, dialog),
            (1 << 0) | dialog,
            "原拍位图不丢"
        );
    }
}
