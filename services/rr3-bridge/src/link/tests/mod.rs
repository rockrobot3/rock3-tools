// SPDX-License-Identifier: Apache-2.0
//! 链路机制集成测试的共享夹具（pty + UDS 对跑——宿主档的"假 rrd"半边）。
//!
//! 用例按场景分册：`relay`（双向往返与不缓冲）、`close`（断链/写窗口/重连
//! 退避）、`slot`（交接槽语义）。本文件只放三册共用的夹具与带超时的读写，
//! 不放断言——没有断言就没有"这一册测的是什么"的歧义。

// 线程在测试结束后自然随进程回收；shutdown 标志让 run_link 里的退避循环
// 不会空转（测试结束时置位即可）。

use super::conn::Rr3LinkSlot;
use super::*;

use std::io::{ErrorKind, Read, Write};
use std::os::raw::c_char;
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod close;
mod relay;
mod slot;

extern "C" {
    /// pty 对（测试伪串口，与 rr-ipc uart 测试同源）。
    fn openpty(
        amaster: *mut i32,
        aslave: *mut i32,
        name: *mut c_char,
        termp: *const std::ffi::c_void,
        winp: *const std::ffi::c_void,
    ) -> i32;
}

/// pty 对 + slave 设备路径（macOS /dev/ttysNNN）。master 返给测试做"对端写手"，
/// slave 保活 fd 由测试持有（bridge 会按路径 open 它自己的两个句柄）。
// c_char 平台差异：aarch64-linux 上是 u8（`c as u8` 冗余），x86_64-linux/macOS
// 上是 i8（cast 必要）——不能裸删，target 无关写法只能保留 cast 抑制该 lint。
#[allow(clippy::unnecessary_cast)]
fn pty_with_path() -> (std::fs::File, std::fs::File, PathBuf) {
    let mut master = 0i32;
    let mut slave = 0i32;
    let mut name = [0 as c_char; 128];
    // SAFETY：三个出参都是本栈合法内存，其余按 NULL 传。
    let rc = unsafe {
        openpty(
            &mut master,
            &mut slave,
            name.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(rc, 0, "openpty 失败: {}", std::io::Error::last_os_error());
    let len = name.iter().position(|&c| c == 0).expect("name 未 NUL 结尾");
    let path: std::vec::Vec<u8> = name[..len].iter().map(|&c| c as u8).collect();
    let path = String::from_utf8(path).expect("pty 路径非 UTF-8");
    // SAFETY：master/slave 都是 openpty 刚出的合法 fd，File 接管并负责 close。
    unsafe {
        (
            std::fs::File::from_raw_fd(master),
            std::fs::File::from_raw_fd(slave),
            PathBuf::from(path),
        )
    }
}

/// 每用例独占的套接字路径（按测试名 + 进程号，避免并行互踩）。
fn sock_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("rr3-bridge-test-{}-{tag}.sock", std::process::id()))
}

/// 起一条测试链路（后台线程跑 run 的单链面），返回关停标志。
fn spawn_link(dev: PathBuf, sock: PathBuf) -> Arc<AtomicBool> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let cfg = BridgeConfig {
        uart: dev,
        baud: RR3_BRIDGE_BAUD_DEFAULT,
        socket: sock,
    };
    let flag = Arc::clone(&shutdown);
    std::thread::Builder::new()
        .name("bridge-under-test".into())
        .spawn(move || {
            let _ = run(cfg, flag);
        })
        .expect("起被测桥失败");
    shutdown
}

/// 每用例看门狗：pty/UDS/桥任一环节挂死（master 是 File，没有读超时面，
/// 桥不转发时 read 会永远阻塞）→ 30s 强杀测试进程，套件不整体挂死。
fn watchdog() {
    std::thread::Builder::new()
        .name("test-watchdog".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_secs(30));
            eprintln!("[test] 看门狗到点：用例 30s 未完成，强杀（101）");
            std::process::exit(101);
        })
        .expect("起看门狗失败");
}

/// accept 返回后等桥主线程把流交接给收发线程（`sink_tx.send` 在 connect
/// 建立后几条指令才落地；不等这一拍，首块 UART 数据可能落进"无连接"窗口
/// 被丢弃计数吃掉——那是真实语义，不是缺陷，测试得让开这个窗口）。
fn settle() {
    std::thread::sleep(Duration::from_millis(100));
}

/// 带 timeout 的 accept（桥 connect 退避最长 1+2+4+…，给足 15s）。
fn accept_timeout(lis: &std::os::unix::net::UnixListener) -> UnixStream {
    lis.set_nonblocking(true).expect("设非阻塞失败");
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        match lis.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false).expect("恢复阻塞失败");
                return s;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "15s 内未见桥 connect（桥没起来？）"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("accept 失败: {e}"),
        }
    }
}

/// UDS 侧带 timeout 的 read_exact（等桥的转发落地；逐读 5s）。
///
/// 批720 根因处置：旧实现用 `set_read_timeout`（setsockopt SO_RCVTIMEO），
/// macOS CI 偶发在**设置超时**这一步失败——把"等数据"建在一条会失败的
/// setsockopt 上，失败面与判据无关。改非阻塞读 + 内部期限：WouldBlock 只是
/// "还没到"，真错误照旧点名（EBADF 等仍是故障）。
fn read_stream_exact(s: &mut UnixStream, buf: &mut [u8]) {
    read_exact_deadline(s, buf, Duration::from_secs(5));
}

/// 非阻塞整段读：期限内读满 `buf`，超时/提前关闭/真错误各自点名。
fn read_exact_deadline(s: &mut UnixStream, buf: &mut [u8], limit: Duration) {
    s.set_nonblocking(true)
        .unwrap_or_else(|e| panic!("设非阻塞失败: {e}"));
    let deadline = Instant::now() + limit;
    let mut done = 0;
    while done < buf.len() {
        match s.read(&mut buf[done..]) {
            Ok(0) => panic!("对端提前关闭（{done}/{}）", buf.len()),
            Ok(n) => done += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "读超时（{done}/{}）", buf.len());
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("读转发流失败: {e}"),
        }
    }
    let _ = s.set_nonblocking(false);
}

/// 重连后的上行投递（批675 补稳）：桥的契约是"重连窗口内的 UART 字节丢弃、
/// 不缓冲"，单发在极慢 runner 上偶发落进窗口。这里零字节超时就重发一整块，
/// 一旦收到首批只等齐剩余（不重发已部分到达的正文，避免重复字节污染对拍）。
///
/// 批720：与 `wait_eof` 同一根因——旧实现靠 `set_read_timeout` 唤醒轮询，
/// 15s 的超时把 800ms 重发节奏拖成 15s（丢块后必超 20s 总期限）；改非阻塞
/// 读 + 10ms 轮询，重发节奏与总期限都按设计值生效。
fn rr3_send_up(master: &mut std::fs::File, conn: &mut UnixStream, payload: &[u8]) {
    conn.set_nonblocking(true)
        .unwrap_or_else(|e| panic!("设非阻塞失败: {e}"));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut got = std::vec::Vec::new();
    let mut sent = 0u32;
    let mut last = Instant::now();
    while got.len() < payload.len() {
        if got.is_empty() && sent < 5 && (sent == 0 || last.elapsed() >= Duration::from_millis(800))
        {
            master.write_all(payload).expect("写 master 失败");
            sent += 1;
            last = Instant::now();
        }
        let mut buf = [0u8; 1024];
        match conn.read(&mut buf) {
            Ok(0) => panic!("连接提前关闭（已收 {}/{}）", got.len(), payload.len()),
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    panic!(
                        "正文未收齐（{}/{})，重发 {sent} 次",
                        got.len(),
                        payload.len()
                    );
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("读转发流失败: {e}"),
        }
    }
    let _ = conn.set_nonblocking(false);
    assert_eq!(got, payload, "重连后的正文必须原样透传");
}

/// read_exact 本体（master File 侧无超时面，由看门狗兜底）。
fn read_exact_timeout<R: Read>(s: &mut R, buf: &mut [u8]) {
    let mut done = 0;
    while done < buf.len() {
        let n = s.read(&mut buf[done..]).expect("读转发流失败");
        assert!(n > 0, "对端提前关闭（转发丢了 {done}/{}）", buf.len());
        done += n;
    }
}

/// 等桥完成新连接的两向交接（批671 去抖动）：上行线程按"有数据才换流"，
/// 接手前的 UART 字节会被丢弃（设计语义，不缓冲）。这里先经 UDS→UART 写一个
/// 探测字节并等它从 master 回来——下行读手接上就证明 `uds_attach` 的交接已
/// 完成（`src.put` 在 `sink.put` 之后），此后的上行正文不会落进丢弃窗口。
/// 固定 `settle()` 在并行负载下会被抢占窗口击穿（实测套件并行 1/8 抖动）。
fn rr3_wait_handoff(master: &mut std::fs::File, conn: &mut UnixStream) {
    conn.write_all(b"H").expect("写下行探测失败");
    let mut one = [0u8; 1];
    loop {
        master
            .read_exact(&mut one)
            .expect("下行探测未回（交接未完成）");
        if one[0] == b'H' {
            return;
        }
        // 空闲后的首写会带一个换行前导（宿主侧写前导机制），不是探测字节。
        assert_eq!(one[0], b'\n', "下行探测前只允许空闲前导");
    }
}

/// 等连接侧 EOF（窗口内见 EOF 返回 true）。
///
/// 批720：与 `read_stream_exact` 同一根因——旧实现用 `set_read_timeout` 设超时，
/// macOS CI 偶发在设置这一步 panic。改非阻塞读 + 期限；`WouldBlock` 到期即
/// "没等到"，真错误照旧点名，不把故障当 EOF。
fn wait_eof(conn: &mut UnixStream, limit: Duration) -> bool {
    conn.set_nonblocking(true)
        .unwrap_or_else(|e| panic!("等 EOF：设非阻塞失败: {e}"));
    let deadline = Instant::now() + limit;
    let mut one = [0u8; 1];
    let out = loop {
        match conn.read(&mut one) {
            Ok(0) => break true,
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("等 EOF：读失败: {e}"),
        }
    };
    let _ = conn.set_nonblocking(false);
    out
}
