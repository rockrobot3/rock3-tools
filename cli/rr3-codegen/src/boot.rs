// SPDX-License-Identifier: Apache-2.0
//! 启动标记单源生成（N-32）：真值点 `rock3-contracts/deploy/image-manifest.toml`
//! `[[target]].boot_markers/negative_markers`；同批生成两份消费副本——
//! 固件 `esp32-periph-base/src/boot/markers_gen.rs`（横幅/芯片点名/失败面常量）与
//! 清单默认 `rock3-tools/deploy/image-manifest-defaults_gen.toml`（image-manifest-gen
//! 缺省标记来源）。任一目标缺标记即收口，不生成带病副本。

use std::path::Path;

use toml::Value;

pub(crate) const FW_OUT: &str = "rock3-tools/firmware/esp32-periph-base/src/boot/markers_gen.rs";
pub(crate) const DEFAULTS_OUT: &str = "rock3-tools/deploy/image-manifest-defaults_gen.toml";
const CONTRACT: &str = "rock3-contracts/deploy/image-manifest.toml";

struct Rr3TargetMarkers {
    id: String,
    boot: Vec<String>,
    negative: Vec<String>,
}

fn rr3_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

/// 目标标记数组：缺段/非数组/空表/空串/含非字符串逐项点名（fail-closed）。
fn rr3_marker_arr(t: &Value, key: &str, id: &str, errs: &mut Vec<String>) -> Vec<String> {
    let Some(arr) = t.get(key).and_then(Value::as_array) else {
        errs.push(format!("target {id} 缺数组 {key}"));
        return Vec::new();
    };
    if arr.is_empty() {
        errs.push(format!("target {id} 的 {key} 为空"));
        return Vec::new();
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        match item.as_str() {
            Some(s) if !s.is_empty() => out.push(s.to_string()),
            _ => errs.push(format!("target {id} 的 {key}[{i}] 须为非空字符串")),
        }
    }
    out
}

/// 逐目标读标记（缺 [[target]] 段即收口）。
fn rr3_markers(doc: &Value, errs: &mut Vec<String>) -> Vec<Rr3TargetMarkers> {
    let Some(arr) = doc.get("target").and_then(Value::as_array) else {
        errs.push("image-manifest.toml 缺 [[target]] 段".into());
        return Vec::new();
    };
    let mut out: Vec<Rr3TargetMarkers> = Vec::with_capacity(arr.len());
    for t in arr {
        let Some(id) = rr3_str(t, "id") else {
            errs.push("[[target]] 缺 id".into());
            continue;
        };
        if out.iter().any(|x| x.id == id) {
            errs.push(format!(
                "[[target]] id 重复: {id}（默认清单按 id 成表，重复即坏档）"
            ));
        }
        let boot = rr3_marker_arr(t, "boot_markers", &id, errs);
        let negative = rr3_marker_arr(t, "negative_markers", &id, errs);
        out.push(Rr3TargetMarkers { id, boot, negative });
    }
    out
}

fn rr3_find<'a>(list: &'a [Rr3TargetMarkers], id: &str) -> Option<&'a Rr3TargetMarkers> {
    list.iter().find(|t| t.id == id)
}

#[derive(Default)]
struct Rr3EspMarks {
    surface: String,
    chip_classic: String,
    chip_s3: String,
    ready: String,
    fail: String,
    halt: String,
}

const READY_MARK: &str = "[periph] boot stage=ready";

/// 单个 ESP 目标的标记形状门（横幅前缀/芯片点名尾空格/最终就绪/失败面恰两项）。
fn rr3_esp_check(tag: &str, t: &Rr3TargetMarkers, errs: &mut Vec<String>) -> bool {
    if t.boot.len() != 3 {
        errs.push(format!(
            "target {tag} 的 boot_markers 须恰 3 项（横幅+芯片点名+最终就绪）"
        ));
        return false;
    }
    let mut ok = true;
    if !t.boot[0].starts_with("[periph] surface=") {
        errs.push(format!(
            "target {tag} 的 boot_markers[0] 须为 [periph] surface= 前缀"
        ));
        ok = false;
    }
    if !t.boot[1].starts_with("[periph] chip=") | !t.boot[1].ends_with(' ') {
        errs.push(format!(
            "target {tag} 的 boot_markers[1] 须为 [periph] chip=... 且以空格结尾（供固件拼 pins= 后缀）"
        ));
        ok = false;
    }
    if t.boot[2] != READY_MARK {
        errs.push(format!(
            "target {tag} 的 boot_markers[2] 须为最终就绪 {READY_MARK:?}（早停会丢后续 halt/能力行）"
        ));
        ok = false;
    }
    if t.negative.len() != 2 {
        errs.push(format!(
            "target {tag} 的 negative_markers 须恰 2 项（失败面+停机面）"
        ));
        ok = false;
    }
    ok
}

fn rr3_esp_same(classic: &Rr3TargetMarkers, s3: &Rr3TargetMarkers, errs: &mut Vec<String>) {
    if classic.boot.first() != s3.boot.first() {
        errs.push("esp32-classic 与 esp32-s3 的横幅标记须一致".into());
    }
    if classic.boot.get(2) != s3.boot.get(2) {
        errs.push("esp32-classic 与 esp32-s3 的最终就绪标记须一致".into());
    }
    if classic.negative != s3.negative {
        errs.push("esp32-classic 与 esp32-s3 的失败面标记须一致".into());
    }
}

/// ESP 双目标形态门：横幅/芯片点名/失败面常量直接从标记表取，形状不对逐项点名。
fn rr3_esp_markers(list: &[Rr3TargetMarkers], errs: &mut Vec<String>) -> Rr3EspMarks {
    let classic = rr3_find(list, "esp32-classic");
    let s3 = rr3_find(list, "esp32-s3");
    if classic.is_none() {
        errs.push("image-manifest.toml 缺 target esp32-classic".into());
    }
    if s3.is_none() {
        errs.push("image-manifest.toml 缺 target esp32-s3".into());
    }
    let (Some(classic), Some(s3)) = (classic, s3) else {
        return Rr3EspMarks::default();
    };
    let ok = rr3_esp_check("esp32-classic", classic, errs) & rr3_esp_check("esp32-s3", s3, errs);
    rr3_esp_same(classic, s3, errs);
    if !ok | !errs.is_empty() {
        return Rr3EspMarks::default();
    }
    Rr3EspMarks {
        surface: classic.boot[0].clone(),
        chip_classic: classic.boot[1].clone(),
        chip_s3: s3.boot[1].clone(),
        ready: classic.boot[2].clone(),
        fail: classic.negative[0].clone(),
        halt: classic.negative[1].clone(),
    }
}

fn rr3_fw_text(
    surface: &str,
    chip_classic: &str,
    chip_s3: &str,
    ready: &str,
    fail: &str,
    halt: &str,
) -> String {
    format!(
        "// SPDX-License-Identifier: Apache-2.0\n\
         // @generated by rock3-tools/cli/rr3-codegen from rock3-contracts/deploy/image-manifest.toml — DO NOT EDIT\n\
         // 真值点：[[target]].boot_markers/negative_markers（与清单默认 image-manifest-defaults_gen.toml 同源）。\n\n\
         pub(crate) const RR3_BOOT_SURFACE: &str = {surface:?};\n\
         #[cfg(feature = \"esp32\")]\n\
         pub(crate) const RR3_BOOT_CHIP_CLASSIC: &str = {chip_classic:?};\n\
         #[cfg(feature = \"esp32s3\")]\n\
         pub(crate) const RR3_BOOT_CHIP_S3: &str = {chip_s3:?};\n\
         pub(crate) const RR3_BOOT_READY: &str = {ready:?};\n\
         pub(crate) const RR3_BOOT_FAIL: &str = {fail:?};\n\
         pub(crate) const RR3_BOOT_HALT: &str = {halt:?};\n"
    )
}

fn rr3_toml_str(s: &str) -> String {
    let esc = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{esc}\"")
}

fn rr3_toml_arr(xs: &[String]) -> String {
    let items: Vec<String> = xs.iter().map(|s| rr3_toml_str(s)).collect();
    format!("[{}]", items.join(", "))
}

fn rr3_defaults_text(list: &[Rr3TargetMarkers]) -> String {
    let mut out = String::from(
        "# SPDX-License-Identifier: Apache-2.0\n\
         # @generated by rock3-tools/cli/rr3-codegen from rock3-contracts/deploy/image-manifest.toml — DO NOT EDIT\n\
         # 目标启动标记默认（image-manifest-gen 缺省来源；手改必被门 ⑨-d 重跑 diff 抓红）。\n\n\
         schema_version = 1\nschema = \"image-manifest-defaults\"\n",
    );
    for t in list {
        out.push_str(&format!(
            "\n[target.{}]\nboot_markers = {}\nnegative_markers = {}\n",
            rr3_toml_str(&t.id),
            rr3_toml_arr(&t.boot),
            rr3_toml_arr(&t.negative),
        ));
    }
    out
}

/// 生成固件常量与清单默认两份文本（坏真值点折进 errs，调用方统一收口）。
pub(crate) fn rr3_boot_gen(root: &Path, errs: &mut Vec<String>) -> (String, String) {
    let raw = crate::rr3_read(root, CONTRACT);
    let doc: Value = match raw.parse() {
        Ok(v) => v,
        Err(e) => {
            errs.push(format!("image-manifest.toml 解析失败（启动标记）: {e}"));
            return (String::new(), String::new());
        }
    };
    let schema = doc.get("schema_version").and_then(Value::as_integer);
    if (schema != Some(1)) | (rr3_str(&doc, "schema").as_deref() != Some("image-manifest")) {
        errs.push("image-manifest.toml schema_version/schema 不符".into());
    }
    let list = rr3_markers(&doc, errs);
    let marks = rr3_esp_markers(&list, errs);
    if !errs.is_empty() {
        return (String::new(), String::new());
    }
    (
        rr3_fw_text(
            &marks.surface,
            &marks.chip_classic,
            &marks.chip_s3,
            &marks.ready,
            &marks.fail,
            &marks.halt,
        ),
        rr3_defaults_text(&list),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "schema_version = 1\nschema = \"image-manifest\"\n\
[[target]]\nid = \"esp32-classic\"\nboot_markers = [\"[periph] surface=esp-rs-std\", \"[periph] chip=esp32 \", \"[periph] boot stage=ready\"]\nnegative_markers = [\"启动失败\", \"显式停机\"]\n\
[[target]]\nid = \"esp32-s3\"\nboot_markers = [\"[periph] surface=esp-rs-std\", \"[periph] chip=esp32s3 \", \"[periph] boot stage=ready\"]\nnegative_markers = [\"启动失败\", \"显式停机\"]\n\
[[target]]\nid = \"rk3566\"\nboot_markers = [\"Linux version\"]\nnegative_markers = [\"Kernel panic\"]\n";

    fn gen_with(text: &str) -> (String, String, Vec<String>) {
        let dir =
            std::env::temp_dir().join(format!("rr3-cg-boot-{}-{}", std::process::id(), text.len()));
        let _ = std::fs::remove_dir_all(&dir);
        let rel = dir.join("rock3-contracts/deploy");
        std::fs::create_dir_all(&rel).unwrap();
        std::fs::write(rel.join("image-manifest.toml"), text).unwrap();
        let mut errs = Vec::new();
        let (fw, defs) = rr3_boot_gen(&dir, &mut errs);
        let _ = std::fs::remove_dir_all(&dir);
        (fw, defs, errs)
    }

    #[test]
    fn fw_and_defaults_same_source() {
        let (fw, defs, errs) = gen_with(GOOD);
        assert!(errs.is_empty(), "{errs:?}");
        assert!(fw.contains("const RR3_BOOT_SURFACE: &str = \"[periph] surface=esp-rs-std\";"));
        assert!(fw.contains("const RR3_BOOT_CHIP_CLASSIC: &str = \"[periph] chip=esp32 \";"));
        assert!(fw.contains("const RR3_BOOT_CHIP_S3: &str = \"[periph] chip=esp32s3 \";"));
        assert!(fw.contains("const RR3_BOOT_READY: &str = \"[periph] boot stage=ready\";"));
        assert!(fw.contains("const RR3_BOOT_FAIL: &str = \"启动失败\";"));
        assert!(fw.contains("const RR3_BOOT_HALT: &str = \"显式停机\";"));
        assert!(fw.contains("@generated by rock3-tools/cli/rr3-codegen"));
        let doc: Value = toml::from_str(&defs).unwrap();
        let t = &doc["target"]["esp32-s3"];
        assert_eq!(t["boot_markers"].as_array().unwrap().len(), 3);
        assert_eq!(
            t["boot_markers"][2].as_str(),
            Some("[periph] boot stage=ready")
        );
        assert_eq!(
            t["boot_markers"][1].as_str(),
            Some("[periph] chip=esp32s3 ")
        );
        assert_eq!(t["negative_markers"][0].as_str(), Some("启动失败"));
        assert_eq!(
            doc["target"]["rk3566"]["boot_markers"][0].as_str(),
            Some("Linux version")
        );
    }

    #[test]
    fn bad_markers_fail_closed() {
        let bad = GOOD.replace(
            "negative_markers = [\"启动失败\", \"显式停机\"]\n[[target]]\nid = \"esp32-s3\"",
            "negative_markers = []\n[[target]]\nid = \"esp32-s3\"",
        );
        let (fw, defs, errs) = gen_with(&bad);
        assert!(!errs.is_empty(), "空标记须点名拒收");
        assert!(
            errs.iter().any(|e| e.contains("negative_markers")),
            "{errs:?}"
        );
        assert!(fw.is_empty() && defs.is_empty(), "带病真值点不得出生成物");
    }

    /// 重复 target id 必须点名拒（默认清单按 id 成表，重复即坏档）。
    #[test]
    fn dup_target_id_rejected() {
        let dup = format!(
            "{GOOD}[[target]]\nid = \"rk3566\"\nboot_markers = [\"x\"]\nnegative_markers = [\"y\"]\n"
        );
        let (fw, defs, errs) = gen_with(&dup);
        assert!(errs.iter().any(|e| e.contains("id 重复")), "{errs:?}");
        assert!(fw.is_empty() && defs.is_empty(), "带病真值点不得出生成物");
    }
}
