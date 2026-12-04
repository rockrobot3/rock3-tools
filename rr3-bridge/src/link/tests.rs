// SPDX-License-Identifier: Apache-2.0
//! 链路机制集成测试（pty + UDS 对跑——宿主档的"假 rrd"半边）。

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

/// 交接槽语义：只保留最新一条，旧句柄在换手瞬间关闭（防"接了就关"的
/// 反复重连把 fd 攒到耗尽）。旧句柄关闭用对端 EOF 证明。
#[test]
fn slot_keeps_previous() {
    let slot = Rr3LinkSlot::new();
    assert!(slot.take().is_none(), "空槽取走必须为 None");
    let (a, mut a_peer) = UnixStream::pair().expect("pair 失败");
    let (b, mut b_peer) = UnixStream::pair().expect("pair 失败");
    assert!(slot.put(1, a).is_none(), "首个放入不顶替");
    assert!(slot.put(2, b).is_some(), "第二个放入必须顶掉旧的");
    // macOS 的 AF_UNIX 上 SO_RCVTIMEO 不被接受（EINVAL），这里用非阻塞读：
    // 旧句柄已关 → 立即 0（EOF）；未关 → WouldBlock。
    a_peer.set_nonblocking(true).expect("设非阻塞失败");
    let mut one = [0u8; 1];
    match a_peer.read(&mut one) {
        Ok(0) => {}
        other => panic!("旧句柄必须在换手时关闭（读得 {other:?}）"),
    }
    let (gen, mut got) = slot.take().expect("槽里应有最新连接");
    assert_eq!(gen, 2, "槽必须带回最新连接代号");
    assert!(slot.take().is_none(), "取走后槽必须为空");
    b_peer.write_all(b"x").expect("写最新连接对端失败");
    got.set_nonblocking(true).expect("设非阻塞失败");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match got.read(&mut one) {
            Ok(1) => break,
            Ok(_) => panic!("最新连接读到空"),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "最新连接 2s 内不可读");
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("读最新连接失败: {e}"),
        }
    }
    assert_eq!(one[0], b'x', "最新连接必须仍可用");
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
fn read_stream_exact(s: &mut UnixStream, buf: &mut [u8]) {
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("设读超时失败");
    read_exact_timeout(s, buf);
}

/// 重连后的上行投递（批675 补稳）：桥的契约是"重连窗口内的 UART 字节丢弃、
/// 不缓冲"，单发在极慢 runner 上偶发落进窗口。这里零字节超时就重发一整块，
/// 一旦收到首批只等齐剩余（不重发已部分到达的正文，避免重复字节污染对拍）。
fn rr3_send_up(master: &mut std::fs::File, conn: &mut UnixStream, payload: &[u8]) {
    conn.set_read_timeout(Some(Duration::from_secs(15)))
        .expect("设读超时失败");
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
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if Instant::now() > deadline {
                    panic!(
                        "正文未收齐（{}/{})，重发 {sent} 次",
                        got.len(),
                        payload.len()
                    );
                }
            }
            Err(e) => panic!("读转发流失败: {e}"),
        }
    }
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

/// 双向透传逐字节恒等（含坏 magic 垃圾——桥不认识帧是零策略的字节面证据）。
/// 1000B 载荷跨 512B 块边界，顺带证明分块重组不丢不改。
#[test]
fn relay_directions() {
    watchdog();
    let (mut master, _keep, dev) = pty_with_path();
    let sock = sock_path("relay");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let _shutdown = spawn_link(dev, sock.clone());
    let mut conn = accept_timeout(&lis);
    settle();

    // 上行：master（UART 对端）→ 桥 → UDS
    let up: std::vec::Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    use std::io::Write as _;
    master.write_all(&up).expect("写 master 失败");
    let mut got = vec![0u8; up.len()];
    read_stream_exact(&mut conn, &mut got);
    assert_eq!(got, up, "上行必须逐字节恒等（跨块）");

    // 下行：UDS → 桥 → master；开头塞坏 magic 头字节——桥必须原样搬运
    let mut down: std::vec::Vec<u8> = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x52, 0x52, 0x33];
    down.extend((0..600u32).map(|i| (i % 253) as u8));
    conn.write_all(&down).expect("写 conn 失败");
    // 桥对板链路的**首个下行突发**带空闲前导 `\n`（rr-ipc Rr3UartConn
    // tx_idle_preamble：帧失步根因处置，板面把孤立 \n 当空行跳过）——
    // master 侧先吃掉它，再按恒等比对其余字节。
    let mut pre = [0u8; 1];
    read_exact_timeout(&mut master, &mut pre);
    assert_eq!(pre[0], 0x0A, "下行首突发必须以空闲前导 \\n 开头");
    let mut got2 = vec![0u8; down.len()];
    read_exact_timeout(&mut master, &mut got2);
    assert_eq!(got2, down, "下行必须逐字节恒等（垃圾也不改写）");
}

/// 三态之一：UDS 未就绪期间上行丢弃且**不缓冲**——先写的字节在连接建立后
/// 不得冒出来，后写的照常透传。
#[test]
fn upstream_buffered() {
    watchdog();
    let (mut master, _keep, dev) = pty_with_path();
    let sock = sock_path("discard");
    let _ = std::fs::remove_file(&sock); // 刻意无监听
    let _shutdown = spawn_link(dev, sock.clone());
    use std::io::Write as _;

    // 断连窗口：桥在退避里，此刻写的一律丢弃
    std::thread::sleep(Duration::from_millis(300));
    let lost: std::vec::Vec<u8> = (0..700u32).map(|i| (i % 249) as u8).collect();
    master.write_all(&lost).expect("写丢失段失败");
    std::thread::sleep(Duration::from_millis(400)); // 丢弃落地（不缓冲）

    // 建立"rrd"：桥应在其后的退避拍上连进来
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let mut conn = accept_timeout(&lis);
    settle();
    let kept: std::vec::Vec<u8> = (0..400u32).map(|i| (i % 241) as u8).collect();
    master.write_all(&kept).expect("写保留段失败");
    let mut got = vec![0u8; kept.len()];
    read_stream_exact(&mut conn, &mut got);
    assert_eq!(
        got, kept,
        "连接后的字节必须原样透传，断连窗口的字节不得冒头（不缓冲）"
    );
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

/// 三态之三：UDS 断链而 UART 存活——rrd 侧断开后，桥保住 UART 并重连，
/// 第二条连接上透传恢复。
#[test]
fn uds_uart_reconnects() {
    watchdog();
    let (mut master, _keep, dev) = pty_with_path();
    let sock = sock_path("heal");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let _shutdown = spawn_link(dev, sock.clone());
    let conn1 = accept_timeout(&lis);

    // rrd 侧断链（模拟 rrd 重启窗口）：丢弃测试侧半边，桥的 rd 侧见 EOF
    drop(conn1);
    let mut conn2 = accept_timeout(&lis); // 桥应在退避后重连
    rr3_wait_handoff(&mut master, &mut conn2);
    let payload: std::vec::Vec<u8> = (0..500u32).map(|i| (i % 247) as u8).collect();
    rr3_send_up(&mut master, &mut conn2, &payload);
}

/// 零读拍不是 EOF（批654）：UART 静默跨过多个读拍后链路必须仍存活——上行
/// 线程的零读只表示"此刻无数据"，不得报 UartDead 关链；随后来数据照常透传。
#[test]
fn quiet_uart_stays_alive() {
    watchdog();
    let (mut master, _keep, dev) = pty_with_path();
    let sock = sock_path("quiet");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let _shutdown = spawn_link(dev, sock.clone());
    let mut conn = accept_timeout(&lis);
    settle();
    // 静默 >4 个读拍（250ms/拍）：若零读被误判成断链，桥会关 UDS。
    std::thread::sleep(Duration::from_millis(1200));
    let payload = b"still-alive";
    use std::io::Write as _;
    master.write_all(payload).expect("写 master 失败");
    let mut got = [0u8; 11];
    read_stream_exact(&mut conn, &mut got);
    assert_eq!(&got, &payload[..], "静默期后链路必须仍存活并透传");
}

/// 下行写预算（批654）：对端（pty master）停读灌满发送队列后，桥的下行写必须
/// 在窗口内显形为 `UartDead` 并关 UDS——缺省阻塞写会让下行线程永挂、桥成僵尸
/// （与 UDS 侧 5s 写窗口同一事故面）。预算 5s；读侧给 12s 上界、4s 下界。
#[test]
fn uart_write_stall_detected() {
    watchdog();
    let (_master, _keep, dev) = pty_with_path();
    let sock = sock_path("wstall");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let _shutdown = spawn_link(dev, sock.clone());
    let mut conn = accept_timeout(&lis);
    settle();

    // 写手线程灌满 pty 发送队列（master 全程不读）；桥下行写在预算后报
    // UartDead 并关闭本连接——读侧应见 EOF（或 EPIPE/ECONNRESET）。
    let mut writer = conn.try_clone().expect("clone 失败");
    let payload = vec![0x5Au8; 4 * 1024 * 1024];
    let h = std::thread::spawn(move || {
        let _ = writer.write_all(&payload);
    });
    conn.set_read_timeout(Some(Duration::from_secs(12)))
        .expect("设读超时失败");
    let t0 = Instant::now();
    let mut one = [0u8; 1];
    let closed = loop {
        match conn.read(&mut one) {
            Ok(0) => break true,
            Ok(_) => continue, // 下行回读不该有字节，容错跳过
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break false
            }
            Err(_) => break true,
        }
    };
    let dt = t0.elapsed();
    assert!(closed, "12s 内 UDS 未关闭：下行写窗口未生效（桥僵尸形状）");
    assert!(
        dt >= Duration::from_secs(4),
        "过早关链（写窗口未生效或过小）={dt:?}"
    );
    let _ = h.join();
}

/// 上行挂断（批666）：pty master 关闭（拔线形状）后，上行线程经批665 的
/// `BrokenPipe → UartDead` 报主线程；主线程 shutdown UDS 并收掉双向线程——
/// 连接侧必须在窗口内见 EOF。旧实现只 close kill 半边（dup fd），下行线程
/// 仍阻塞在旧流读上，对端永远等不到 EOF（拔线后连接僵死）。
#[test]
fn uart_hangup_closes_uds() {
    watchdog();
    let (master, _keep, dev) = pty_with_path();
    let sock = sock_path("uhup");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let shutdown = spawn_link(dev, sock.clone());
    let mut conn = accept_timeout(&lis);
    settle();
    drop(master); // 拔线：slave 侧 poll 报挂断，read 归零 → BrokenPipe → UartDead
    assert!(
        wait_eof(&mut conn, Duration::from_secs(10)),
        "10s 内 UDS 未关闭：旧写手仍攥着连接（UartDead 收口不全）"
    );
    shutdown.store(true, Ordering::SeqCst);
}

/// 等连接侧 EOF（窗口内见 EOF 返回 true）。
fn wait_eof(conn: &mut UnixStream, limit: Duration) -> bool {
    conn.set_read_timeout(Some(limit)).expect("设读超时失败");
    let mut one = [0u8; 1];
    loop {
        match conn.read(&mut one) {
            Ok(0) => return true,
            Ok(_) => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return false
            }
            Err(_) => return true,
        }
    }
}

/// 短命链路退避（批667）：pty master 关闭后设备节点仍在位（slave 保活），
/// 桥若立即重开会形成"开设备→起双向线程→UartDead"的热自旋。断链后 2s
/// 窗口内新 UDS 接受次数必须 ≤2（1s 退避只放行一次重连）。
#[test]
fn uart_hangup_backoff() {
    watchdog();
    let (master, _keep, dev) = pty_with_path();
    let sock = sock_path("uback");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let shutdown = spawn_link(dev, sock.clone());
    let mut conn = accept_timeout(&lis);
    settle();
    drop(master);
    assert!(
        wait_eof(&mut conn, Duration::from_secs(10)),
        "断链未显形（前置收口面）"
    );
    lis.set_nonblocking(true).expect("设非阻塞失败");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut accepted = 0u32;
    while Instant::now() < deadline {
        match lis.accept() {
            Ok((s, _)) => {
                accepted += 1;
                drop(s);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("accept 失败: {e}"),
        }
    }
    assert!(
        accepted <= 2,
        "2s 内重连 {accepted} 次：短命链路未退避（热自旋）"
    );
    shutdown.store(true, Ordering::SeqCst);
}

/// 重连不吃旧消息（批668）：rrd 断链后，收口 shutdown 会唤醒另一个数据面
/// 线程补报一条 UdsDead（旧代）；重连后残留消息若被新连接的看守读到，会把
/// 刚接上的连接当场判死（接了就关的自持环）。新连接必须存活并能透传。
#[test]
fn uds_reconnect_keeps_new() {
    watchdog();
    let (mut master, _keep, dev) = pty_with_path();
    let sock = sock_path("ustale");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let shutdown = spawn_link(dev, sock.clone());
    let conn1 = accept_timeout(&lis);
    settle();
    // 先断链，再让上行线程有字节可写（写旧连接必失败 → 补报一条旧代 UdsDead）
    drop(conn1);
    master.write_all(b"kick").expect("写 master 失败");
    let mut conn2 = accept_timeout(&lis);
    rr3_wait_handoff(&mut master, &mut conn2);
    rr3_send_up(&mut master, &mut conn2, b"alive");
    shutdown.store(true, Ordering::SeqCst);
}
