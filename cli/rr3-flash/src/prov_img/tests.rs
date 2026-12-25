// SPDX-License-Identifier: Apache-2.0
//! 工厂镜像供给分区注入测试：ext4 真镜像写读回、白名单拒路、非 ext4 拒路。

use super::*;
use crate::args::rr3_parse;
use crate::tests::rr3_tmp;

const RR3_VALID_PROV: &str = "schema_version = \"1\"\nsku = \"pi4b-solo\"\nsn = \"SN0001\"\nchannel = \"factory\"\nprofile = \"pi4b-solo\"\n";

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_ext4_img(dir: &Path) -> PathBuf {
    let img = dir.join("boot.ext4");
    let f = File::create(&img).unwrap();
    f.set_len(8 * 1024 * 1024).unwrap();
    let st = Command::new("mkfs.ext4")
        .args(["-q", "-F"])
        .arg(&img)
        .status()
        .expect("mkfs.ext4 缺失");
    assert!(st.success(), "mkfs.ext4 失败");
    img
}

#[test]
fn image_inject_ext4_readback() {
    let dir = rr3_tmp("provi");
    let img = rr3_ext4_img(&dir);
    let prov = dir.join("rr3-provision.toml");
    std::fs::write(&prov, RR3_VALID_PROV).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "pi4b",
        "--image",
        img.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
        "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&rr3_cmd_prov_img(&a).unwrap()).unwrap();
    assert_eq!(v["command"], "provision-image");
    assert_eq!(v["fs"], "ext4");
    assert_eq!(v["partition_injected"], true);
    assert_eq!(v["readback"], true);
    assert_eq!(v["partition_path"], RR3_PROV_DEST);
    let back = rr3_img_dbg(&img, &format!("cat {RR3_PROV_DEST}")).unwrap();
    assert!(back.status.success());
    assert_eq!(String::from_utf8(back.stdout).unwrap(), RR3_VALID_PROV);
}

#[test]
fn image_inject_rejects_bad_prov() {
    let dir = rr3_tmp("provibad");
    let img = rr3_ext4_img(&dir);
    let prov = dir.join("bad.toml");
    std::fs::write(&prov, format!("{RR3_VALID_PROV}extra = \"x\"\n")).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "pi4b",
        "--image",
        img.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
    ]);
    let e = rr3_cmd_prov_img(&a).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    let back = rr3_img_dbg(&img, &format!("cat {RR3_PROV_DEST}")).unwrap();
    assert!(
        !back.status.success() || back.stdout.is_empty(),
        "坏供给不得注入"
    );
}

#[test]
fn image_inject_rejects_non_ext4() {
    let dir = rr3_tmp("provifs");
    let img = dir.join("blank.img");
    std::fs::write(&img, vec![0u8; 4096]).unwrap();
    let prov = dir.join("rr3-provision.toml");
    std::fs::write(&prov, RR3_VALID_PROV).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "pi4b",
        "--image",
        img.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
    ]);
    let e = rr3_cmd_prov_img(&a).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(
        e.msg.contains("vfat"),
        "非 ext4 须点名 vfat/mtools: {}",
        e.msg
    );
}
