// SPDX-License-Identifier: Apache-2.0
//! host-distro 部署包供给嵌入夹具：正例回读、坏供给与缺失包负例。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;

const RR3_VALID_PROV: &str = "schema_version = \"1\"\nsku = \"host-distro\"\nsn = \"SN0001\"\nchannel = \"factory\"\nprofile = \"pi4b-solo\"\n";

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_bundle(dir: &Path) -> PathBuf {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("app.txt"), "payload\n").unwrap();
    let bundle = dir.join("distro.tar.gz");
    let args: Vec<OsString> = vec![
        "-czf".into(),
        bundle.clone().into_os_string(),
        "-C".into(),
        src.into_os_string(),
        ".".into(),
    ];
    rr3_bun_run(&args, "夹具打包").unwrap();
    bundle
}

#[test]
fn bundle_embed_readback() {
    let dir = rr3_tmp("bunok");
    let bundle = rr3_bundle(&dir);
    let prov = dir.join("rr3-provision.toml");
    std::fs::write(&prov, RR3_VALID_PROV).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "host-distro",
        "--image",
        bundle.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
        "--json",
    ]);
    let j = rr3_bundle_inject(&a).unwrap();
    assert!(j.contains("\"readback\":true"), "{j}");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let ex: Vec<OsString> = vec![
        "-xzf".into(),
        bundle.clone().into_os_string(),
        "-C".into(),
        out.clone().into_os_string(),
    ];
    rr3_bun_run(&ex, "验证解包").unwrap();
    assert_eq!(
        std::fs::read_to_string(out.join(RR3_BUN_NAME)).unwrap(),
        RR3_VALID_PROV
    );
    assert_eq!(
        std::fs::read_to_string(out.join("app.txt")).unwrap(),
        "payload\n"
    );
}

#[test]
fn bundle_rejects_bad_prov() {
    let dir = rr3_tmp("bunbad");
    let bundle = rr3_bundle(&dir);
    let before = std::fs::read(&bundle).unwrap();
    let prov = dir.join("bad.toml");
    std::fs::write(&prov, format!("{RR3_VALID_PROV}extra = \"x\"\n")).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "host-distro",
        "--image",
        bundle.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
    ]);
    let e = rr3_bundle_inject(&a).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert_eq!(std::fs::read(&bundle).unwrap(), before, "坏供给不得改包");
}

#[test]
fn bundle_missing_rejects() {
    let dir = rr3_tmp("bunmiss");
    let prov = dir.join("rr3-provision.toml");
    std::fs::write(&prov, RR3_VALID_PROV).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "host-distro",
        "--image",
        dir.join("no.tar.gz").to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
    ]);
    let e = rr3_bundle_inject(&a).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
}

/// 重打包临时位被预置符号链接：独占建拒绝跟链写穿（受害者与原包均不动）。
#[cfg(unix)]
#[test]
fn bundle_tmp_symlink_not_followed() {
    let dir = rr3_tmp("bunlink");
    let bundle = rr3_bundle(&dir);
    let before = std::fs::read(&bundle).unwrap();
    let prov = dir.join("rr3-provision.toml");
    std::fs::write(&prov, RR3_VALID_PROV).unwrap();
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "ORIGINAL").unwrap();
    let tmp = PathBuf::from(format!("{}.{}.tmp", bundle.display(), std::process::id()));
    std::os::unix::fs::symlink(&victim, &tmp).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "host-distro",
        "--image",
        bundle.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
    ]);
    let e = rr3_bundle_inject(&a).unwrap_err();
    assert_eq!(e.code, RR3_FLASH, "{e:?}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "ORIGINAL");
    assert_eq!(std::fs::read(&bundle).unwrap(), before, "失败不得改原包");
}

/// R3-a2：部署包回读与期望供给不一致须拒（回读不一致负例）。
#[test]
fn bundle_readback_mismatch_rejects() {
    let dir = rr3_tmp("bunrb");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join(RR3_BUN_NAME), "sn = \"OTHER\"\n").unwrap();
    let bundle = dir.join("b.tar.gz");
    let args: Vec<OsString> = vec![
        "-czf".into(),
        bundle.clone().into_os_string(),
        "-C".into(),
        src.into_os_string(),
        ".".into(),
    ];
    rr3_bun_run(&args, "夹具打包").unwrap();
    let e = rr3_bun_verify(&bundle, RR3_VALID_PROV).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("回读不一致"), "{}", e.msg);
}
