// SPDX-License-Identifier: Apache-2.0
// 资源预算生成器单测：真矩阵正例与超限/越界门负例。

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn real_matrix() -> String {
    let real = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../rock3-contracts/deploy/firmware-matrix.toml"
    );
    std::fs::read_to_string(real).expect("读真矩阵")
}

fn gen_with(text: &str) -> (String, Vec<String>) {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rr3-cg-res-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let rel = dir.join("rock3-contracts/deploy");
    std::fs::create_dir_all(&rel).unwrap();
    std::fs::write(rel.join("firmware-matrix.toml"), text).unwrap();
    let mut errs = Vec::new();
    let out = rr3_res_gen(&dir, &mut errs);
    let _ = std::fs::remove_dir_all(&dir);
    (out, errs)
}

#[test]
fn real_matrix_ok() {
    let (out, errs) = gen_with(&real_matrix());
    assert!(errs.is_empty(), "{errs:?}");
    assert!(out.contains("RR3_ST_CLOUD_TTS: usize = 24576"));
    assert!(out.contains("RR3_BUF_PLAY_RING: usize = 16384"));
    assert!(out.contains("活动线程栈超矩阵预算"));
}

#[test]
fn over_budget_fails() {
    let base = real_matrix();
    let cases = [
        (
            "stack_budget_bytes = 190464",
            "stack_budget_bytes = 100000",
            "stack_budget_bytes",
        ),
        ("max_threads = 14", "max_threads = 3", "max_threads"),
        (
            "audio_buffer_bytes = 20480",
            "audio_buffer_bytes = 1024",
            "audio_buffer_bytes",
        ),
        ("gate = \"playout\"", "gate = \"ghost\"", "门越界"),
    ];
    for (from, to, want) in cases {
        assert!(base.contains(from), "真矩阵缺锚点: {from}");
        let (_out, errs) = gen_with(&base.replace(from, to));
        assert!(errs.iter().any(|e| e.contains(want)), "{want}: {errs:?}");
    }
}

/// allowed_features 含非字符串项必须点名拒（坏真值点不得静默跳过）。
#[test]
fn allowed_features_non_string_rejected() {
    let base = real_matrix();
    let bad = base.replace(
        "allowed_features = [\"esp32\",",
        "allowed_features = [123, \"esp32\",",
    );
    assert!(bad != base, "真矩阵缺替换锚点");
    let (_out, errs) = gen_with(&bad);
    assert!(
        errs.iter().any(|e| e.contains("allowed_features[0]")),
        "{errs:?}"
    );
}
