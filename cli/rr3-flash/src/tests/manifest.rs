// SPDX-License-Identifier: Apache-2.0
//! 清单制品路径形制门单测（`tests` 子模块）：`..` 穿越与绝对路径在解析前拒。

use super::*;

#[test]
fn manifest_path_traversal_rej() {
    let dir = rr3_tmp("manpath");
    let (mp, _pubhex) = rr3_fixture(&dir, "pi4b", false);
    let good = std::fs::read_to_string(&mp).unwrap();
    for (tag, bad_path) in [("rel", "../escape.bin"), ("abs", "/etc/passwd")] {
        let bad = good.replacen("path = \"app.bin\"", &format!("path = \"{bad_path}\""), 1);
        let p = dir.join(format!("bad-{tag}.toml"));
        std::fs::write(&p, bad).unwrap();
        let e = crate::manifest::rr3_manifest_load(&p)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(e.code, RR3_MANIFEST, "{tag}");
        assert!(e.msg.contains("单一路径分量"), "{tag}: {e:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 清单 partition_table 形制门：非表/缺键/错型点名拒，不得静默当"未声明"
/// 跳过 app-only 覆盖门；哨兵 path="none"+全零 sha256 仍合法（解析后跳过）。
#[test]
fn manifest_part_table_shape_rej() {
    let dir = rr3_tmp("manpart");
    let (mp, _pubhex) = rr3_fixture(&dir, "pi4b", false);
    let good = std::fs::read_to_string(&mp).unwrap();
    let before = good.split("[partition_table]").next().unwrap();
    let after = good.split("[signing]").nth(1).unwrap();
    let tail = format!("[signing]{after}");
    let zero = "0".repeat(64);
    let cases = [
        (
            "nontable",
            format!("partition_table = \"none\"\n{before}{tail}"),
            "须为表",
        ),
        (
            "nopath",
            format!("{before}[partition_table]\nsha256 = \"{zero}\"\n\n{tail}"),
            "缺 path",
        ),
        (
            "nosha",
            format!("{before}[partition_table]\npath = \"partitions.csv\"\n\n{tail}"),
            "缺 sha256",
        ),
        (
            "badtype",
            format!("{before}[partition_table]\npath = 1\nsha256 = \"{zero}\"\n\n{tail}"),
            "须字符串",
        ),
    ];
    for (tag, text, want) in cases {
        let p = dir.join(format!("part-{tag}.toml"));
        std::fs::write(&p, text).unwrap();
        let e = crate::manifest::rr3_manifest_load(&p)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(e.code, RR3_MANIFEST, "{tag}");
        assert!(e.msg.contains(want), "{tag}: {e:?}");
    }
    let ok_text =
        format!("{before}[partition_table]\npath = \"none\"\nsha256 = \"{zero}\"\n\n{tail}");
    let p = dir.join("part-sentinel.toml");
    std::fs::write(&p, ok_text).unwrap();
    let m = crate::manifest::rr3_manifest_load(&p).unwrap();
    assert_eq!(m.part_path.as_deref(), Some("none"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_bad_offset_rej() {
    let dir = rr3_tmp("manoff");
    let (mp, _pubhex) = rr3_fixture(&dir, "pi4b", false);
    let good = std::fs::read_to_string(&mp).unwrap();
    for (tag, bad_off) in [("neg", "-1"), ("str", "\"0x10000\"")] {
        let bad = good.replacen("offset = 0", &format!("offset = {bad_off}"), 1);
        let p = dir.join(format!("off-{tag}.toml"));
        std::fs::write(&p, bad).unwrap();
        let e = crate::manifest::rr3_manifest_load(&p)
            .map(|_| ())
            .unwrap_err();
        assert_eq!(e.code, RR3_MANIFEST, "{tag}");
        assert!(e.msg.contains("offset"), "{tag}: {e:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// R3-a1：7 目标 × 9 命令显式矩阵（无空值/无 deferred）、maturity 如实、
/// 矩阵 na 格由矩阵守卫直接返 unsupported（不再落入通用兜底）。
#[test]
fn targets_matrix_7x9() {
    use crate::adapter::{rr3_adapter_of, Rr3TargetAdapter, RR3_MATRIX_CMDS};
    use crate::targets::rr3_targets;
    let list = rr3_targets().unwrap();
    assert_eq!(list.len(), 7);
    for t in &list {
        assert_eq!(t.commands.len(), RR3_MATRIX_CMDS.len(), "{} 矩阵格数", t.id);
        assert!(
            matches!(
                t.maturity.as_str(),
                "reference" | "host-tested" | "board-tested"
            ),
            "{} maturity={}",
            t.id,
            t.maturity
        );
        for cmd in RR3_MATRIX_CMDS {
            let c = t
                .commands
                .get(cmd)
                .unwrap_or_else(|| panic!("{} 缺格 {cmd}", t.id));
            assert!(
                matches!(c.status.as_str(), "supported" | "na"),
                "{} {cmd} status={}",
                t.id,
                c.status
            );
            assert!(!c.reason.trim().is_empty(), "{} {cmd} 空原因", t.id);
            let declared = rr3_adapter_of(t).rr3_supported().contains(&cmd);
            assert_eq!(
                declared,
                c.status == "supported",
                "{} {cmd} 矩阵/适配器不一致",
                t.id
            );
        }
        if matches!(t.id.as_str(), "k1" | "k3") {
            assert_eq!(t.maturity, "reference", "{} 未到板只能 reference", t.id);
        }
    }
    let j: Json = serde_json::from_str(&rr3_run(&["targets", "--json"]).unwrap()).unwrap();
    let arr = j["targets"].as_array().unwrap();
    assert_eq!(arr.len(), 7);
    for t in arr {
        assert!(t["maturity"].is_string(), "targets --json 缺 maturity");
        let cmds = t["commands"].as_object().unwrap();
        assert_eq!(cmds.len(), 9, "{} commands 非 9 格", t["id"]);
        for (cmd, c) in cmds {
            assert!(
                !c["reason"].as_str().unwrap_or("").is_empty(),
                "{cmd} 空原因"
            );
        }
    }
    let e = rr3_run(&["ota-push", "--target", "esp32-classic"]).unwrap_err();
    assert_eq!(e.code, RR3_UNSUPPORTED);
    assert!(e.msg.contains("A/B 槽"), "na 格须点名原因: {e:?}");
    let e = rr3_run(&["ota-push", "--target", "k1"]).unwrap_err();
    assert_eq!(e.code, RR3_UNSUPPORTED);
    assert!(e.msg.contains("rr3-ota-ctl"), "na 格原因: {e:?}");
    let e = rr3_run(&["provision-image", "--target", "esp32-s3"]).unwrap_err();
    assert_eq!(e.code, RR3_UNSUPPORTED);
    assert!(e.msg.contains("NVS"), "ESP 供给注入敞口须如实 na: {e:?}");
}
