// SPDX-License-Identifier: Apache-2.0
//! host-distro 快照备份/回滚夹具：正例回滚、快照源缺失与 CRC 不符负例。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_root(dir: &Path) -> PathBuf {
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("etc/rockrobot3")).unwrap();
    std::fs::create_dir_all(root.join("var/lib/dpkg")).unwrap();
    std::fs::write(
        root.join("etc/rockrobot3/config.toml"),
        "version = \"0.0.8\"\n",
    )
    .unwrap();
    std::fs::write(root.join("var/lib/dpkg/status"), "Package: rockrobot3\n").unwrap();
    root
}

#[test]
fn host_snapshot_roundtrip() {
    let dir = rr3_tmp("hostsnap");
    let root = rr3_root(&dir);
    let out = dir.join("host-snap.tar.gz");
    let b = rr3_args(&[
        "backup",
        "--target",
        "host-distro",
        "--root",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--json",
    ]);
    let j = rr3_host_backup(&b).unwrap();
    assert!(j.contains("\"adapter\":\"host-snapshot\""), "{j}");
    assert!(crate::bkmeta::rr3_bk_meta_path(&out).exists());
    std::fs::write(root.join("etc/rockrobot3/config.toml"), "broken\n").unwrap();
    let rec = rr3_args(&[
        "recover",
        "--target",
        "host-distro",
        "--root",
        root.to_str().unwrap(),
        "--from",
        out.to_str().unwrap(),
        "--yes",
    ]);
    let r = rr3_host_recover(&rec).unwrap();
    assert!(r.contains("恢复 PASS"), "{r}");
    let got = std::fs::read_to_string(root.join("etc/rockrobot3/config.toml")).unwrap();
    assert_eq!(got, "version = \"0.0.8\"\n");
}

#[test]
fn host_snapshot_missing_src() {
    let dir = rr3_tmp("hostsnapmiss");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let out = dir.join("snap.tar.gz");
    let b = rr3_args(&[
        "backup",
        "--target",
        "host-distro",
        "--root",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    let e = rr3_host_backup(&b).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert!(e.msg.contains("快照源缺失"), "{}", e.msg);
}

/// 临时位被预置符号链接：独占建拒绝跟链写穿（受害者与快照目标均不动）。
#[cfg(unix)]
#[test]
fn host_snapshot_tmp_symlink_not_followed() {
    let dir = rr3_tmp("hostsnaplink");
    let root = rr3_root(&dir);
    let out = dir.join("snap.tar.gz");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "ORIGINAL").unwrap();
    let tmp = dir.join(format!("snap.tar.gz.{}.tmp", std::process::id()));
    std::os::unix::fs::symlink(&victim, &tmp).unwrap();
    let b = rr3_args(&[
        "backup",
        "--target",
        "host-distro",
        "--root",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    let e = rr3_host_backup(&b).unwrap_err();
    assert_eq!(e.code, RR3_FLASH, "{e:?}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "ORIGINAL");
    assert!(!out.exists());
}

#[test]
fn host_snapshot_crc_mismatch() {
    let dir = rr3_tmp("hostsnapcrc");
    let root = rr3_root(&dir);
    let out = dir.join("snap.tar.gz");
    let b = rr3_args(&[
        "backup",
        "--target",
        "host-distro",
        "--root",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    rr3_host_backup(&b).unwrap();
    let mut data = std::fs::read(&out).unwrap();
    data[0] ^= 0xFF;
    std::fs::write(&out, data).unwrap();
    std::fs::write(root.join("etc/rockrobot3/config.toml"), "keep\n").unwrap();
    let rec = rr3_args(&[
        "recover",
        "--target",
        "host-distro",
        "--root",
        root.to_str().unwrap(),
        "--from",
        out.to_str().unwrap(),
        "--yes",
    ]);
    let e = rr3_host_recover(&rec).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("不符"), "{}", e.msg);
    assert_eq!(
        std::fs::read_to_string(root.join("etc/rockrobot3/config.toml")).unwrap(),
        "keep\n",
        "CRC 不符不得解包覆盖"
    );
}
