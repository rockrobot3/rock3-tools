// SPDX-License-Identifier: Apache-2.0
//! 交接槽册：只保留最新一条连接，旧句柄在换手瞬间关闭。

use super::*;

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
