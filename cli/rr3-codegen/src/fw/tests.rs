// SPDX-License-Identifier: Apache-2.0
//! 固件能力推导与生成单元测试。

use super::*;

const CLASSIC: &str = "schema_version = 5\n[enabled_slots]\n\
rr3-act = [\"act.servo\"]\nrr3-interact = [\"ui.face\"]\n\
rr3-sense = [\"audio.capture\", \"audio.vad\"]\n";

const S3: &str = "schema_version = 5\n[enabled_slots]\n\
rr3-act = [\"act.servo\"]\n\
rr3-brain = [\"cognition.dialog\", \"cognition.asr\", \"cognition.llm\", \"cognition.tts\"]\n\
rr3-connect = [\"net.wifi\"]\nrr3-interact = [\"ui.face\", \"audio.playback\"]\n\
rr3-sense = [\"audio.capture\", \"audio.vad\"]\n";

fn gen(classic: &str, s3: &str) -> (String, String, String, Vec<String>) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rr3-cg-fw-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let v = dir.join("rock3-profiles/variants");
    let p = dir.join("rock3-profiles/products");
    std::fs::create_dir_all(&v).unwrap();
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(v.join("esp32-mini.toml"), classic).unwrap();
    std::fs::write(p.join("esp32s3-mini.toml"), s3).unwrap();
    let mut errs = Vec::new();
    let (env, c, s) = rr3_fw_gen(&dir, &mut errs);
    let _ = std::fs::remove_dir_all(&dir);
    (env, c, s, errs)
}

#[test]
fn plan_from_slots() {
    let (env, c, s, errs) = gen(CLASSIC, S3);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(env.contains("RR3_FW_FEATURES_CLASSIC=esp32,voice-local,face\n"));
    assert!(env.contains("RR3_FW_FEATURES_S3=esp32s3,voice-local,face,playout,autonomy,cloud\n"));
    assert!(c.contains("factory, app, factory, 0x10000, 0x3f0000,"));
    assert!(!c.contains("spool,"));
    assert!(s.contains("ota_0, app, ota_0,") && s.contains("ota_1, app, ota_1,"));
    assert!(s.contains("spool, data, undefined,"));
    assert!(s.contains("otadata, data, ota,"));
}

#[test]
fn cloud_needs_playout() {
    let bad = S3.replace(
        "rr3-interact = [\"ui.face\", \"audio.playback\"]",
        "rr3-interact = [\"ui.face\"]",
    );
    let (_, _, s, errs) = gen(CLASSIC, &bad);
    assert!(
        errs.iter().any(|e| e.contains("audio.playback")),
        "{errs:?}"
    );
    assert!(s.is_empty());
}

#[test]
fn geometry_fails_closed() {
    let mut errs = Vec::new();
    let (parts, flash) = rr3_parts("esp32s3", true);
    rr3_part_errs("esp32s3", true, &parts, flash, &mut errs);
    assert!(errs.is_empty(), "{errs:?}");
    let mut bad = parts.clone();
    bad[3].off = 0x700000;
    rr3_part_errs("esp32s3", true, &bad, flash, &mut errs);
    assert!(errs.iter().any(|e| e.contains("重叠")), "{errs:?}");
    let mut small = parts;
    small[4].size = 0x300000;
    let mut e2 = Vec::new();
    rr3_part_errs("esp32s3", true, &small, flash, &mut e2);
    assert!(e2.iter().any(|e| e.contains("尺寸不等")), "{e2:?}");
}

/// 格位项非字符串必须点名拒，不得静默跳过（坏项静默丢会悄悄少一条 feature 轴）。
#[test]
fn slot_item_non_string_rejected() {
    let bad = CLASSIC.replace("rr3-act = [\"act.servo\"]", "rr3-act = [123]");
    let (_, c, _, errs) = gen(&bad, S3);
    assert!(
        errs.iter().any(|e| e.contains("enabled_slots.rr3-act[0]")),
        "{errs:?}"
    );
    assert!(c.is_empty(), "带病装配单不得出 classic 分区表");
}
