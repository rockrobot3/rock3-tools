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
