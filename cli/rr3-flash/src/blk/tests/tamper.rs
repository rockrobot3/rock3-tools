// SPDX-License-Identifier: Apache-2.0
//! 块烧录制品同源复核测试（S49-446）：清单验过后制品被换包须拒且零写入。

use super::*;

#[test]
fn blk_tampered_art_rejected() {
    let dir = rr3_tmp("blktamper");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let (view, dev) = rr3_view(&dir, true);
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--yes",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let img = crate::esp::rr3_art_path(&p.manifest, &p.manifest.artifacts[0]);
    let mut bytes = std::fs::read(&img).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(&img, &bytes).unwrap();
    let e = rr3_blk_flash_with(&view, &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("校验失败"), "{}", e.msg);
    assert_eq!(
        std::fs::read(&dev).unwrap(),
        vec![0u8; 8192],
        "拒写零副作用"
    );
}
