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
