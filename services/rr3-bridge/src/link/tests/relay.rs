// SPDX-License-Identifier: Apache-2.0
//! 数据面往返册：双向逐字节恒等、断连窗口不缓冲、静默零读不误判断链。

use super::*;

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
    // 上行交接必须先实证：桥的 sink.put 在 src.put 之前（uds.rs），下行探测读到 'H'
    // 即证明 sink 槽已投递。若跳过这步，首块 1000B 被 pty 拆成 512+488 时，sink
    // 恰在两次读之间挂上会吞掉 512B、只转发尾部 488B——`rr3_send_up` 只在零字节时
    // 重发，部分到达无法自愈（批1343 实证 488/1000 卡死）。
    rr3_wait_handoff(&mut master, &mut conn);

    // 上行：master（UART 对端）→ 桥 → UDS
    let up: std::vec::Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    rr3_send_up(&mut master, &mut conn, &up);

    // 下行：UDS → 桥 → master；开头塞坏 magic 头字节——桥必须原样搬运
    let mut down: std::vec::Vec<u8> = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x52, 0x52, 0x33];
    down.extend((0..600u32).map(|i| (i % 253) as u8));
    // 探测写过 'H' 已刷新 last_tx；等过前导空闲阈值（20ms）让下行首突发重新带前导
    std::thread::sleep(Duration::from_millis(30));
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
    // 批714 根因修复：交接完成用探测实证（同 `relay_directions`），不再赌 100ms。
    rr3_wait_handoff(&mut master, &mut conn);
    let kept: std::vec::Vec<u8> = (0..400u32).map(|i| (i % 241) as u8).collect();
    // 逐字节相等本身即"不缓冲"的判据：断连窗口的 700 字节若冒头，长度/内容都对不上。
    rr3_send_up(&mut master, &mut conn, &kept);
}

/// 零读拍不是 EOF（批654）：UART 静默跨过多个读拍后链路必须仍存活——上行
/// 线程的零读只表示"此刻无数据"，不得报 UartDead 关链；随后来数据照常透传。
///
/// 批1172 根因修复（CI 实证 `7b873f8c`）：原实现 `settle()`（100ms）后只发一次、
/// 只等一次——与 `relay_directions` 是同一类赌注（批714 已在那边改成零字节重发，
/// 本用例漏改）。首块落进"无连接"窗口就被丢弃，判据侧只剩 5s 读超时，看不出是
/// 交接没完成还是链路真死。改为先用 `rr3_send_up` 投一块证明交接完成，再静默
/// 1.2s（>4 个 250ms 读拍），最后再投一块——**静默后仍透传**才是本用例要断言的
/// 东西；链路若被误关，`rr3_send_up` 读到 Ok(0) 会直接点名"连接提前关闭"，
/// 重发不会掩盖缺陷。
#[test]
fn quiet_uart_stays_alive() {
    watchdog();
    let (mut master, _keep, dev) = pty_with_path();
    let sock = sock_path("quiet");
    let _ = std::fs::remove_file(&sock);
    let lis = std::os::unix::net::UnixListener::bind(&sock).expect("bind 失败");
    let _shutdown = spawn_link(dev, sock.clone());
    let mut conn = accept_timeout(&lis);
    rr3_wait_handoff(&mut master, &mut conn);
    rr3_send_up(&mut master, &mut conn, b"alive");
    // 静默 >4 个读拍（250ms/拍）：若零读被误判成断链，桥会关 UDS。
    std::thread::sleep(Duration::from_millis(1200));
    rr3_send_up(&mut master, &mut conn, b"still-alive");
}
