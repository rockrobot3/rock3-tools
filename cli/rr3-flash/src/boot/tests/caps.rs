// SPDX-License-Identifier: Apache-2.0
//! 启动能力字段校验测试（R5-b）。

use super::*;

#[test]
fn boot_missing_caps_fails() {
    let dir = rr3_tmp("espbootcaps");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let log = dir.join("boot.log");
    std::fs::write(&log, "RockRobot3 boot\nready\n").unwrap();
    let a = rr3_args(&[
        "plan",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let vb = rr3_args(&["verify-boot", "--port", log.to_str().unwrap()]);
    let e = rr3_esp_vboot(&p, &vb).unwrap_err();
    assert_eq!(e.code, RR3_VERIFY_BOOT);
    assert!(e.msg.contains("缺能力字段=features"), "{}", e.msg);
}
