// SPDX-License-Identifier: Apache-2.0
//! UART 行面/帧面收发与主循环。

use std::time::Duration;

use rr_ipc::{Rr3ByteStream, Rr3UartConn};

use crate::app::Board;
use crate::board::{
    FIRST_BYTE_TIMEOUT_MS, FRAME_DRAIN_MAX, FRAME_GAP_BUDGET, LINE_BYTE_TIMEOUT_MS, LINE_MAX,
};

/// 帧面控制面适配（`pre` = 双面分流时已消耗的首字节；帧首读时为 Some(0x31)）。
pub(crate) struct UartIo<'a> {
    pub(crate) uart: &'a mut Rr3UartConn,
    pub(crate) pre: Option<u8>,
}

impl Rr3ByteStream for UartIo<'_> {
    fn rr3_read_into(&mut self, buf: &mut [u8]) -> usize {
        let Some(slot) = buf.first_mut() else {
            return 0;
        };
        if let Some(b) = self.pre.take() {
            *slot = b;
            return 1;
        }
        // 帧内读与行面同一纪律：**字节间超时 + 无进展预算**。旧版直接走阻塞
        // `Read`（VMIN=1 无 VTIME），半帧断线时控制面永久停在 128B 头里——宿主
        // 进程被杀/误码丢字节后再不会有字节到达，只能整机重启。预算用尽折叠为
        // 0（缝上无错误通道，Closed 形状）→ `TornHeader/TornPayload` → 调用方
        // 残尾吞净后复位失步，与 ESP 板侧同名实现同一语义。
        let mut idle = 0u32;
        loop {
            match self.uart.rr3_read_timeout(buf, LINE_BYTE_TIMEOUT_MS) {
                Ok(0) => {
                    idle += 1;
                    if idle >= FRAME_GAP_BUDGET {
                        eprintln!("[periph] 帧内读超时（{FRAME_GAP_BUDGET} 拍无进展，判半帧断线）");
                        return 0;
                    }
                }
                Ok(n) => return n,
                Err(e) => {
                    eprintln!("[periph] 帧面 UART 读失败: {e}");
                    return 0;
                }
            }
        }
    }

    fn rr3_write_all_bytes(&mut self, buf: &[u8]) -> usize {
        self.uart.rr3_write_all_bytes(buf)
    }
}

/// UART 读失败退避档：100ms 起步翻倍、5s 封顶。批665 把挂断从 `Ok(0)` 归成
/// `Err(BrokenPipe)` 后，`Board::run` 的失败路径才真正常走——旧实现每 100ms
/// 一行日志、唤醒同频（设备拔线/对端恒挂断时约 3.6 万行/h）；批673 收口为
/// 有界退避 + 限流打点。
fn rr3_uart_wait(fails: u32) -> Duration {
    let shift = fails.saturating_sub(1).min(6);
    Duration::from_millis(100u64 << shift).min(Duration::from_secs(5))
}

/// 读失败打点判据：首败必打，其后每 30 次一条（5s 封顶时约 2.5min 一条）。
fn rr3_uart_log_now(fails: u32) -> bool {
    fails == 1 || fails % 30 == 0
}

/// 一次读失败的收口：累计次数、按判据点名、返回本次退避时长。
fn rr3_uart_fail(fails: &mut u32, e: &std::io::Error) -> Duration {
    *fails = fails.saturating_add(1);
    let wait = rr3_uart_wait(*fails);
    if rr3_uart_log_now(*fails) {
        eprintln!(
            "[periph] UART 读失败（连续 {} 次，{}ms 后重试）: {e}",
            *fails,
            wait.as_millis()
        );
    }
    wait
}

/// 读成功后的恢复打点：只在从失败态回来时打一行并复位计数。
fn rr3_uart_ok(fails: &mut u32) {
    if *fails > 0 {
        eprintln!("[periph] UART 恢复（此前连续失败 {} 次）", *fails);
        *fails = 0;
    }
}

impl Board {
    pub(crate) fn run(&mut self) -> ! {
        let mut fails = 0u32;
        loop {
            self.maybe_sample_rail();
            let mut first = [0u8; 1];
            match self
                .uart
                .rr3_read_timeout(&mut first, FIRST_BYTE_TIMEOUT_MS)
            {
                Ok(0) => {
                    rr3_uart_ok(&mut fails);
                    continue;
                }
                Ok(_) => rr3_uart_ok(&mut fails),
                Err(e) => {
                    let wait = rr3_uart_fail(&mut fails, &e);
                    std::thread::sleep(wait);
                    continue;
                }
            }
            self.rr3_inbound(first[0]);
        }
    }

    /// 一字节入口分流（批683 自 `run` 拆出，降 CC）：帧面（magic 首字节）或行面
    /// （含坏行的限流打点与 ERR 应答）。
    fn rr3_inbound(&mut self, first: u8) {
        if first == rr_periph_proto::RR3_MAGIC_FIRST {
            self.frame_round(first);
            return;
        }
        match self.read_line(first) {
            Ok(line) => {
                self.line_fail.reset(); // 成功一行即复位"连续失败"
                self.line_round(&line);
            }
            Err(e) => {
                // 按行直打会被坏输入速率放大（100 行/s = 10 万行/时）：
                // 首 3 次逐条、其后每 30 次一条摘要（批683）。
                if self.line_fail.hit() {
                    eprintln!(
                        "[periph] 收行失败（连续第 {} 次）: {e}",
                        self.line_fail.seen()
                    );
                }
                self.reply(&format!("ERR {e}"));
            }
        }
    }

    /// 帧面一轮：收帧 → 协议门 → 分发 → 应答；坏帧丢弃 + 残尾吞净。
    fn frame_round(&mut self, first: u8) {
        let recv = {
            let mut io = UartIo {
                uart: &mut self.uart,
                pre: Some(first),
            };
            periph_mech::frame::frame_recv(&mut io)
        };
        let req = match recv {
            Ok(r) => {
                self.frame_drop.reset(); // 成功一帧即复位"连续失败"
                r
            }
            Err(e) => {
                if self.frame_drop.hit() {
                    eprintln!(
                        "[periph] 帧面丢弃（连续第 {} 次）: {e}",
                        self.frame_drop.seen()
                    );
                }
                self.drain_uart();
                return;
            }
        };
        println!("[periph] 帧面 id={} topic=\"{}\"", req.id, req.topic);
        let result = self.dispatch(&req);
        if let Err(e) = &result {
            eprintln!("[periph] 帧面业务失败 id={}: {e}", req.id);
        }
        let mut io = UartIo {
            uart: &mut self.uart,
            pre: None,
        };
        let clock = &self.clock;
        if let Err(e) = periph_mech::frame::frame_send_response(&mut io, &req, result, clock) {
            eprintln!("[periph] 应答发送失败: {e}");
        }
    }

    fn drain_uart(&mut self) {
        for _ in 0..FRAME_DRAIN_MAX {
            let mut b = [0u8; 1];
            match self.uart.rr3_read_timeout(&mut b, 2) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }

    fn rr3_line_read(&mut self) -> Result<Option<u8>, String> {
        let mut byte = [0u8; 1];
        let n = self
            .uart
            .rr3_read_timeout(&mut byte, LINE_BYTE_TIMEOUT_MS)
            .map_err(|e| format!("uart read 失败: {e}"))?;
        Ok(if n == 0 { None } else { Some(byte[0]) })
    }

    fn rr3_line_next(
        &mut self,
        buf: &mut Vec<u8>,
        idle: &mut u32,
    ) -> Result<Option<String>, String> {
        let Some(b) = self.rr3_line_read()? else {
            *idle += 1;
            if *idle >= 2 {
                return Err("line timeout（半行无进展丢弃）".into());
            }
            return Ok(None);
        };
        *idle = 0;
        if b == b'\n' {
            return Ok(Some(Self::rr3_line_take(buf)));
        }
        if buf.len() >= LINE_MAX {
            self.drain_line_tail();
            return Err("line too long".into());
        }
        buf.push(b);
        Ok(None)
    }

    /// 收一行（半行超时丢弃；'\\r' 剥离；超长吞尾）。
    fn read_line(&mut self, first: u8) -> Result<String, String> {
        if first == b'\n' {
            return Ok(String::new());
        }
        let mut buf: Vec<u8> = Vec::with_capacity(LINE_MAX);
        buf.push(first);
        let mut idle = 0u32;
        loop {
            if let Some(line) = self.rr3_line_next(&mut buf, &mut idle)? {
                return Ok(line);
            }
        }
    }

    /// 行收尾：剥净尾部 '\r'，有损解码（串口噪声不炸行面）。
    fn rr3_line_take(buf: &mut Vec<u8>) -> String {
        while matches!(buf.last(), Some(b'\r')) {
            buf.pop();
        }
        String::from_utf8_lossy(buf).into_owned()
    }

    fn drain_line_tail(&mut self) {
        for _ in 0..(LINE_MAX * 4) {
            let mut b = [0u8; 1];
            match self.uart.rr3_read_timeout(&mut b, LINE_BYTE_TIMEOUT_MS) {
                Ok(0) => return,
                Ok(_) => {
                    if b[0] == b'\n' {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }

    pub(crate) fn reply(&mut self, line: &str) {
        let bytes = format!("{line}\r\n");
        let n = self.uart.rr3_write_all_bytes(bytes.as_bytes());
        if n < bytes.len() {
            if self.reply_short.hit() {
                eprintln!(
                    "[periph] 应答丢字节（连续第 {} 次）{n}/{}: {line}",
                    self.reply_short.seen(),
                    bytes.len()
                );
            }
        } else {
            self.reply_short.reset(); // 写全即复位"连续丢字节"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uart_retry_wait() {
        assert_eq!(rr3_uart_wait(1), Duration::from_millis(100));
        assert_eq!(rr3_uart_wait(2), Duration::from_millis(200));
        assert_eq!(rr3_uart_wait(3), Duration::from_millis(400));
        assert_eq!(rr3_uart_wait(7), Duration::from_secs(5), "6400ms 封顶到 5s");
        assert_eq!(rr3_uart_wait(u32::MAX), Duration::from_secs(5));
    }

    #[test]
    fn uart_retry_log() {
        assert!(rr3_uart_log_now(1), "首败必打");
        assert!(!rr3_uart_log_now(2));
        assert!(rr3_uart_log_now(30), "其后每 30 次一条");
        assert!(!rr3_uart_log_now(31));
    }
}
