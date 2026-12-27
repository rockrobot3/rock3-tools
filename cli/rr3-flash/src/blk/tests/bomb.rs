// SPDX-License-Identifier: Apache-2.0
//! 块设备解压容量上限测试：gzip 炸弹超目标容量须拒且不写盘。

use super::*;

#[test]
fn blk_gzip_bomb_cap() {
    use std::process::{Command, Stdio};
    let dir = rr3_tmp("blkbomb");
    let (view, dev) = rr3_view(&dir, true);
    let gz = dir.join("bomb.bin.gz");
    let Ok(mut child) = Command::new("gzip")
        .arg("-c")
        .stdin(Stdio::piped())
        .stdout(Stdio::from(std::fs::File::create(&gz).unwrap()))
        .spawn()
    else {
        return;
    };
    {
        use std::io::Write;
        let mut sin = child.stdin.take().unwrap();
        sin.write_all(&vec![0u8; 9000]).unwrap();
    }
    if !child.wait().unwrap().success() {
        return;
    }
    let a = rr3_args(&[
        "recover",
        "--target",
        "pi4b",
        "--device",
        dev.to_str().unwrap(),
        "--from",
        gz.to_str().unwrap(),
        "--yes",
    ]);
    let e = rr3_blk_recover_with(&view, &a).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("超过目标设备容量上限 8192B"), "{}", e.msg);
    assert!(std::fs::read(&dev).unwrap().iter().all(|b| *b == 0));
    let _ = std::fs::remove_dir_all(&dir);
}
