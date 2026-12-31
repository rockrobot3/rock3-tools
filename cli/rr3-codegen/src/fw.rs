// SPDX-License-Identifier: Apache-2.0
//! ESP 构建计划生成（N-33 低资源部署）：装配单 `[enabled_slots]` → feature 轴
//! （voice-local/face/playout/autonomy/cloud）与按芯片形态分区表（classic 4MB
//! 无 spool；S3 16MB = factory+ota_0+ota_1+spool+otadata）。真值点仍是两份装配单，
//! 生成物 `fw_plan.env` / `partitions_classic.csv` / `partitions_s3.csv` 由构建与
//! 烧录脚本消费；几何/标签/容量约束在生成期 fail-closed 断言。

use std::path::Path;

use toml::Value;

pub(crate) const ENV_OUT: &str = "rock3-tools/firmware/esp32-periph-base/fw_plan.env";
pub(crate) const CLASSIC_OUT: &str =
    "rock3-tools/firmware/esp32-periph-base/partitions_classic.csv";
pub(crate) const S3_OUT: &str = "rock3-tools/firmware/esp32-periph-base/partitions_s3.csv";

/// 分区条目（真值 = 本文件布局策略 + 装配单能力格；CSV 只是投影）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rr3Part {
    name: &'static str,
    ptype: &'static str,
    subtype: &'static str,
    off: u64,
    size: u64,
}

/// 解析装配单 `[enabled_slots]` 的全部格位（去重升序；缺段/坏形即 errs）。
fn rr3_slots(doc: &Value, tag: &str, errs: &mut Vec<String>) -> Vec<String> {
    let Some(table) = doc.get("enabled_slots").and_then(Value::as_table) else {
        errs.push(format!("{tag} 装配单缺 [enabled_slots]（构建计划无真值）"));
        return Vec::new();
    };
    let mut slots: Vec<String> = Vec::new();
    for (module, val) in table {
        let Some(arr) = val.as_array() else {
            errs.push(format!("{tag} enabled_slots.{module} 必须是数组"));
            continue;
        };
        for s in arr.iter().filter_map(Value::as_str) {
            if !slots.iter().any(|x| x == s) {
                slots.push(s.to_string());
            }
        }
    }
    slots.sort();
    if slots.is_empty() {
        errs.push(format!("{tag} enabled_slots 为空（无法推导 feature 轴）"));
    }
    slots
}

/// 格位 → 五轴开关（顺序：voice-local, face, playout, autonomy, cloud）。
fn rr3_flags(slots: &[String]) -> [bool; 5] {
    let has = |s: &str| slots.iter().any(|x| x == s);
    let cog = slots.iter().any(|s| s.starts_with("cognition."));
    [
        has("audio.capture") || has("audio.vad"),
        has("ui.face"),
        has("audio.playback"),
        has("net.wifi") || cog,
        cog,
    ]
}

fn rr3_feat_errs(tag: &str, flags: [bool; 5], errs: &mut Vec<String>) {
    let checks = [
        (
            [flags[4], !flags[0]].iter().all(|x| *x),
            "启用 cognition.* 但缺 audio.capture/vad（cloud 需 voice-local）",
        ),
        (
            [flags[4], !flags[2]].iter().all(|x| *x),
            "启用 cognition.* 但缺 audio.playback（cloud 需 playout）",
        ),
    ];
    for (hit, msg) in checks {
        if hit {
            errs.push(format!("{tag} {msg}"));
        }
    }
}

/// 格位 → feature 轴（顺序确定：chip, voice-local, face, playout, autonomy, cloud）。
fn rr3_feats(chip_feat: &str, slots: &[String], tag: &str, errs: &mut Vec<String>) -> Vec<String> {
    let flags = rr3_flags(slots);
    rr3_feat_errs(tag, flags, errs);
    let mut out = vec![chip_feat.to_string()];
    for (i, name) in ["voice-local", "face", "playout", "autonomy", "cloud"]
        .iter()
        .enumerate()
    {
        if flags[i] {
            out.push((*name).to_string());
        }
    }
    out
}

fn rr3_head() -> [Rr3Part; 2] {
    [
        Rr3Part {
            name: "nvs",
            ptype: "data",
            subtype: "nvs",
            off: 0x9000,
            size: 0x6000,
        },
        Rr3Part {
            name: "phy_init",
            ptype: "data",
            subtype: "phy",
            off: 0xf000,
            size: 0x1000,
        },
    ]
}

fn rr3_tail_s3() -> [Rr3Part; 5] {
    [
        Rr3Part {
            name: "factory",
            ptype: "app",
            subtype: "factory",
            off: 0x10000,
            size: 0x300000,
        },
        Rr3Part {
            name: "ota_0",
            ptype: "app",
            subtype: "ota_0",
            off: 0x310000,
            size: 0x500000,
        },
        Rr3Part {
            name: "ota_1",
            ptype: "app",
            subtype: "ota_1",
            off: 0x810000,
            size: 0x500000,
        },
        Rr3Part {
            name: "spool",
            ptype: "data",
            subtype: "undefined",
            off: 0xd10000,
            size: 0x100000,
        },
        Rr3Part {
            name: "otadata",
            ptype: "data",
            subtype: "ota",
            off: 0xe10000,
            size: 0x2000,
        },
    ]
}

fn rr3_tail_esp(cloud: bool) -> Vec<Rr3Part> {
    let factory = Rr3Part {
        name: "factory",
        ptype: "app",
        subtype: "factory",
        off: 0x10000,
        size: if cloud { 0x2f0000 } else { 0x3f0000 },
    };
    let mut tail = vec![factory];
    if cloud {
        tail.push(Rr3Part {
            name: "spool",
            ptype: "data",
            subtype: "undefined",
            off: 0x300000,
            size: 0x100000,
        });
    }
    tail
}

/// 芯片形态 → 分区布局（classic 4MB；S3 16MB 带 OTA 双槽）。
fn rr3_parts(chip: &str, cloud: bool) -> (Vec<Rr3Part>, u64) {
    let mut parts = rr3_head().to_vec();
    let flash = if chip == "esp32s3" {
        parts.extend(rr3_tail_s3());
        16 * 1024 * 1024
    } else {
        parts.extend(rr3_tail_esp(cloud));
        4 * 1024 * 1024
    };
    (parts, flash)
}

fn rr3_align_ok(p: &Rr3Part) -> bool {
    p.off.is_multiple_of(0x1000) && p.size > 0 && p.size.is_multiple_of(0x1000)
}

fn rr3_app_ok(p: &Rr3Part) -> bool {
    p.ptype != "app" || (p.off.is_multiple_of(0x10000) && p.size.is_multiple_of(0x10000))
}

fn rr3_geom_errs(chip: &str, parts: &[Rr3Part], flash: u64, errs: &mut Vec<String>) {
    let mut prev_end = 0u64;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 && p.off < prev_end {
            errs.push(format!(
                "{chip} 分区 {} 与前一槽重叠（off={:#x}）",
                p.name, p.off
            ));
        }
        if !rr3_align_ok(p) {
            errs.push(format!("{chip} 分区 {} 偏移/尺寸未按 4KB 对齐", p.name));
        }
        if !rr3_app_ok(p) {
            errs.push(format!("{chip} app 分区 {} 未按 64KB 对齐", p.name));
        }
        prev_end = p.off + p.size;
    }
    if prev_end > flash {
        errs.push(format!(
            "{chip} 分区表越界：end={prev_end:#x} > flash={flash:#x}"
        ));
    }
}

fn rr3_s3_errs(parts: &[Rr3Part], errs: &mut Vec<String>) {
    let label = |n: &str| parts.iter().find(|p| p.name == n);
    for n in ["ota_0", "ota_1", "spool", "otadata"] {
        if label(n).is_none() {
            errs.push(format!("S3 分区表缺 {n}（OTA 选槽/存储承载必需）"));
        }
    }
    if let (Some(a), Some(b)) = (label("ota_0"), label("ota_1")) {
        if a.size != b.size {
            errs.push(format!(
                "S3 ota_0/ota_1 尺寸不等（{:#x} vs {:#x}）",
                a.size, b.size
            ));
        }
    }
}

fn rr3_label_errs(chip: &str, cloud: bool, parts: &[Rr3Part], errs: &mut Vec<String>) {
    let has = |n: &str| parts.iter().any(|p| p.name == n);
    if !has("factory") {
        errs.push(format!("{chip} 分区表缺 factory"));
    }
    if chip == "esp32s3" {
        rr3_s3_errs(parts, errs);
    } else if !cloud && has("spool") {
        errs.push("classic safe 分区表含 spool（无云承载，应释放该区）".into());
    }
}

/// 几何/标签约束（重叠、对齐、越界、必需槽缺位）逐项进 errs。
fn rr3_part_errs(chip: &str, cloud: bool, parts: &[Rr3Part], flash: u64, errs: &mut Vec<String>) {
    rr3_geom_errs(chip, parts, flash, errs);
    rr3_label_errs(chip, cloud, parts, errs);
}

/// 分区表 CSV 文本（ASCII 头注 + 条目）。
fn rr3_csv(profile: &str, chip: &str, flash: u64, feats: &[String], parts: &[Rr3Part]) -> String {
    let mut out = format!(
        "# @generated by rock3-tools/cli/rr3-codegen from {profile} — DO NOT EDIT\n\
         # chip={chip} flash={}MB features={}\n\
         # name, type, subtype, offset, size, flags\n",
        flash / (1024 * 1024),
        feats.join(",")
    );
    for p in parts {
        out.push_str(&format!(
            "{}, {}, {}, {:#x}, {:#x},\n",
            p.name, p.ptype, p.subtype, p.off, p.size
        ));
    }
    out
}

/// 构建计划 env 文本（构建/烧录脚本直接 source；值无空格）。
fn rr3_env(feats: &[String], chip: &str, flash: &str, labels: &str, tag: &str) -> String {
    let up = tag.to_ascii_uppercase();
    format!(
        "RR3_FW_CHIP_{up}={chip}\nRR3_FW_FEATURES_{up}={}\n\
         RR3_FW_PART_{up}=partitions_{}.csv\nRR3_FW_FLASH_{up}={flash}\n\
         RR3_FW_LABELS_{up}={labels}\n",
        feats.join(","),
        tag
    )
}

/// 生成三份构建计划产物（任一装配单坏形/几何不合法即不产出，调用方统一收口）。
pub(crate) fn rr3_fw_gen(root: &Path, errs: &mut Vec<String>) -> (String, String, String) {
    let specs = [
        ("esp32", "classic", "4mb", crate::pins::CLASSIC_PROFILE),
        ("esp32s3", "s3", "16mb", crate::pins::S3_PROFILE),
    ];
    let mut env = String::from(
        "# @generated by rock3-tools/cli/rr3-codegen from rock3-profiles — DO NOT EDIT\n\
         RR3_FW_PLAN_VERSION=1\n",
    );
    let mut csvs = [String::new(), String::new()];
    for (ix, (chip, tag, flash_txt, profile)) in specs.iter().enumerate() {
        let raw = crate::rr3_read(root, profile);
        let doc: Value = match raw.parse() {
            Ok(v) => v,
            Err(e) => {
                errs.push(format!("{profile} 解析失败（构建计划）: {e}"));
                continue;
            }
        };
        let before = errs.len();
        let slots = rr3_slots(&doc, tag, errs);
        let feats = rr3_feats(chip, &slots, tag, errs);
        let cloud = feats.iter().any(|f| f == "cloud");
        let (parts, flash) = rr3_parts(chip, cloud);
        rr3_part_errs(chip, cloud, &parts, flash, errs);
        if errs.len() != before {
            continue;
        }
        let labels = parts.iter().map(|p| p.name).collect::<Vec<_>>().join(",");
        env.push_str(&rr3_env(&feats, chip, flash_txt, &labels, tag));
        csvs[ix] = rr3_csv(profile, chip, flash, &feats, &parts);
    }
    (env, csvs[0].clone(), csvs[1].clone())
}

#[cfg(test)]
mod tests {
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
        assert!(
            env.contains("RR3_FW_FEATURES_S3=esp32s3,voice-local,face,playout,autonomy,cloud\n")
        );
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
}
