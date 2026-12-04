// SPDX-License-Identifier: Apache-2.0
//! 板侧稳态错误打点限流：连续前 3 次逐条、其后每 30 次一条摘要。
//!
//! 逐帧/逐行错误（帧面丢弃、收行失败、应答丢字节）按输入速率直打：对端持续
//! 发坏帧时 100 帧/s 就是 10 万行/时，日志本身会把排障面淹掉。限流只压日志，
//! 处理动作（吞残尾、回 ERR、继续收发）一律照走；成功一次即复位（连续语义，
//! 不是终身预算）。
//!
//! 五端口共用（pi/esp32 同形）：判据与计数在这里单点，适配层只负责拼文案。

/// 打点判据（纯函数）：`n` = 本轮之前的连续次数（0 起）。
/// 前 3 次全打，其后每 30 次（第 30/60/… 次）留一条摘要。
pub fn rr3_log_gate(n: u32) -> bool {
    n < 3 || n.saturating_add(1) % 30 == 0
}

/// 连续错误计数器（配 [`rr3_log_gate`]）：`hit` 累计并判定本次是否打点，
/// 成功路径调 `reset` 复位。饱和计数不 panic、不回绕。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Rr3LogCount {
    n: u32,
}

impl Rr3LogCount {
    /// 记一次错误；`true` = 本次该打点（累计次数用 [`Self::seen`] 读）。
    pub fn hit(&mut self) -> bool {
        let seen = self.n;
        self.n = self.n.saturating_add(1);
        rr3_log_gate(seen)
    }

    /// 本轮之前的累计次数（打点文案用）。
    pub fn seen(&self) -> u32 {
        self.n
    }

    /// 成功一次即复位：限流按"连续"计，不是终身预算。
    pub fn reset(&mut self) {
        self.n = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 判据形状：前 3 次全打、第 30/60… 次留摘要，其余静默。
    #[test]
    fn gate_shape() {
        assert!(rr3_log_gate(0) && rr3_log_gate(1) && rr3_log_gate(2));
        assert!(!rr3_log_gate(3) && !rr3_log_gate(28));
        assert!(rr3_log_gate(29), "第 30 次留一条摘要");
        assert!(!rr3_log_gate(30));
        assert!(rr3_log_gate(59), "第 60 次留一条摘要");
    }

    /// 计数器语义：命中序列 1/2/3 打点、4 起静默、第 30 次再打；reset 后重新
    /// 从"前 3 次全打"起步；饱和不回绕。
    #[test]
    fn count_hits_and_reset() {
        let mut c = Rr3LogCount::default();
        assert!(c.hit() && c.hit() && c.hit(), "前 3 次全打");
        assert_eq!(c.seen(), 3, "seen 是累计次数");
        assert!(!c.hit(), "第 4 次静默");
        for _ in 0..25 {
            let _ = c.hit();
        }
        assert!(c.hit(), "第 30 次留摘要");
        c.reset();
        assert_eq!(c.seen(), 0);
        assert!(c.hit(), "复位后重新从首 3 次起步");

        let mut sat = Rr3LogCount { n: u32::MAX };
        let _ = sat.hit();
        assert_eq!(sat.seen(), u32::MAX, "饱和不回绕");
    }
}
