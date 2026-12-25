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
