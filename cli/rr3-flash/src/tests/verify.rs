// SPDX-License-Identifier: Apache-2.0
//! 制品形制门测试（S49-132）：清单制品为符号链接时验签/校验须拒。

use super::{rr3_fixture, rr3_run, rr3_tmp};
use crate::err::RR3_INTEGRITY;

#[test]
fn verify_art_symlink_rej() {
    let dir = rr3_tmp("versym");
    let (mp, _) = rr3_fixture(&dir, "esp32-s3", false);
    let img = dir.join("app.bin");
    let real = dir.join("real.bin");
    std::fs::rename(&img, &real).unwrap();
    std::os::unix::fs::symlink(&real, &img).unwrap();
    let e = rr3_run(&[
        "verify",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
    ])
    .unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("符号链接"), "{}", e.msg);
}
