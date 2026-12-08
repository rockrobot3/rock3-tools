// SPDX-License-Identifier: Apache-2.0
//! 断链与重连册：写窗口显形、拔线收口、短命退避、旧代消息与热链恢复。

use super::*;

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
    conn.set_nonblocking(true).expect("设非阻塞失败");
    let limit = Duration::from_secs(12);
    let t0 = Instant::now();
    let mut one = [0u8; 1];
    let closed = loop {
        match conn.read(&mut one) {
            Ok(0) => break true,
            Ok(_) => continue, // 下行回读不该有字节，容错跳过
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if t0.elapsed() >= limit {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(20));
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
