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

fn rr3_fat_img(dir: &Path) -> PathBuf {
    let img = dir.join("boot.fat");
    let mut f = File::create(&img).unwrap();
    f.set_len(8 * 1024 * 1024).unwrap();
    let opts = fatfs::FormatVolumeOptions::new()
        .bytes_per_cluster(512)
        .fat_type(fatfs::FatType::Fat16);
    fatfs::format_volume(&mut f, opts).unwrap();
    f.sync_all().unwrap();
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
    let back = rr3_img_dbg(img.to_str().unwrap(), &format!("cat {RR3_PROV_DEST}")).unwrap();
    assert!(back.status.success());
    assert_eq!(String::from_utf8(back.stdout).unwrap(), RR3_VALID_PROV);
}

#[test]
fn image_inject_vfat_readback() {
    let dir = rr3_tmp("provifat");
    let img = rr3_fat_img(&dir);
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
    assert_eq!(v["fs"], "vfat");
    assert_eq!(v["partition_path"], RR3_PROV_VFAT);
    assert_eq!(v["partition_injected"], true);
    assert_eq!(v["readback"], true);
    let f = File::open(&img).unwrap();
    let fs = fatfs::FileSystem::new(f, fatfs::FsOptions::new()).unwrap();
    let mut back = String::new();
    fs.root_dir()
        .open_file(RR3_PROV_VFAT)
        .unwrap()
        .read_to_string(&mut back)
        .unwrap();
    assert_eq!(back, RR3_VALID_PROV);
}

fn rr3_disk_img(dir: &Path) -> PathBuf {
    let part = rr3_fat_img(dir);
    let disk = dir.join("pi.img");
    let mut f = File::create(&disk).unwrap();
    f.set_len(16 * 1024 * 1024).unwrap();
    let mut p = File::open(&part).unwrap();
    f.seek(SeekFrom::Start(2048 * 512)).unwrap();
    std::io::copy(&mut p, &mut f).unwrap();
    let mut mbr = [0u8; 512];
    mbr[446 + 4] = 0x0C;
    mbr[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
    mbr[446 + 12..446 + 16].copy_from_slice(&16384u32.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    f.seek(SeekFrom::Start(0)).unwrap();
    f.write_all(&mbr).unwrap();
    f.sync_all().unwrap();
    disk
}

#[test]
fn image_inject_mbr_fat_readback() {
    let dir = rr3_tmp("providisk");
    let img = rr3_disk_img(&dir);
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
    assert_eq!(v["fs"], "vfat-mbr");
    assert_eq!(v["partition_path"], RR3_PROV_VFAT);
    assert_eq!(v["partition_injected"], true);
    assert_eq!(v["readback"], true);
    let slice = Rr3Slice::new(&img, 2048 * 512, 16384 * 512).unwrap();
    let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
    let mut back = String::new();
    fs.root_dir()
        .open_file(RR3_PROV_VFAT)
        .unwrap()
        .read_to_string(&mut back)
        .unwrap();
    assert_eq!(back, RR3_VALID_PROV);
}

/// MBR 分区越界（镜像截断）须拒且不得扩展镜像（S49-425）。
#[test]
fn image_inject_rejects_truncated_mbr() {
    let dir = rr3_tmp("provitrunc");
    let img = rr3_disk_img(&dir);
    let f = OpenOptions::new().write(true).open(&img).unwrap();
    f.set_len(4096).unwrap();
    drop(f);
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
    assert!(e.msg.contains("超出镜像长度"), "须点名分区越界: {}", e.msg);
    assert_eq!(
        fs::metadata(&img).unwrap().len(),
        4096,
        "拒绝路径不得扩展镜像"
    );
}

/// 整文件 vfat 截断（BPB 声明 8MiB、实际 2MiB）须拒，不得当完好镜像注入（S49-425）。
#[test]
fn image_inject_rejects_truncated_vfat() {
    let dir = rr3_tmp("proviftrunc");
    let img = rr3_fat_img(&dir);
    let f = OpenOptions::new().write(true).open(&img).unwrap();
    f.set_len(2 * 1024 * 1024).unwrap();
    drop(f);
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
        e.msg.contains("vfat 镜像截断"),
        "须点名 BPB 截断: {}",
        e.msg
    );
    assert_eq!(
        fs::metadata(&img).unwrap().len(),
        2 * 1024 * 1024,
        "拒绝路径不得扩展镜像"
    );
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
    let back = rr3_img_dbg(img.to_str().unwrap(), &format!("cat {RR3_PROV_DEST}")).unwrap();
    assert!(
        !back.status.success() || back.stdout.is_empty(),
        "坏供给不得注入"
    );
}

/// 镜像同 fd 绑定（S49-452）：打开后原路径被改名/移走，注入仍须写同一 inode
/// （旧实现后续按路径重开，改名即失败；换链则可写穿目标）。
#[test]
fn image_inject_survives_path_unlink() {
    let dir = rr3_tmp("provifd");
    let img = rr3_fat_img(&dir);
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "pi4b",
        "--image",
        img.to_str().unwrap(),
        "--json",
    ]);
    let mut f = rr3_img_file(&img).unwrap();
    let moved = dir.join("moved.fat");
    fs::rename(&img, &moved).unwrap();
    let out = rr3_img_apply(&a, img.to_str().unwrap(), &mut f, RR3_VALID_PROV).unwrap();
    assert!(out.contains("\"readback\":true"), "{out}");
    let back = File::open(&moved).unwrap();
    let fs = fatfs::FileSystem::new(back, fatfs::FsOptions::new()).unwrap();
    let mut s = String::new();
    fs.root_dir()
        .open_file(RR3_PROV_VFAT)
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    assert_eq!(s, RR3_VALID_PROV);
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

#[test]
fn image_inject_rejects_symlinks() {
    use std::os::unix::fs::symlink;
    let dir = rr3_tmp("provisym");
    let img = rr3_ext4_img(&dir);
    let prov = dir.join("rr3-provision.toml");
    std::fs::write(&prov, RR3_VALID_PROV).unwrap();
    let img_link = dir.join("img.link");
    symlink(&img, &img_link).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "pi4b",
        "--image",
        img_link.to_str().unwrap(),
        "--from",
        prov.to_str().unwrap(),
    ]);
    let e = rr3_cmd_prov_img(&a).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("符号链接"), "镜像符号链接须拒: {}", e.msg);
    let prov_link = dir.join("prov.link");
    symlink(&prov, &prov_link).unwrap();
    let a = rr3_args(&[
        "provision-image",
        "--target",
        "pi4b",
        "--image",
        img.to_str().unwrap(),
        "--from",
        prov_link.to_str().unwrap(),
    ]);
    let e = rr3_cmd_prov_img(&a).unwrap_err();
    assert_eq!(e.code, RR3_USAGE);
    assert!(e.msg.contains("符号链接"), "供给符号链接须拒: {}", e.msg);
}

/// R3-a2：block/rockchip 目标均可注入整盘镜像（k1/k3/rk3566）。
#[test]
fn image_inject_multi_targets() {
    for target in ["rk3566", "k1", "k3"] {
        let dir = rr3_tmp(&format!("provmt-{target}"));
        let img = rr3_disk_img(&dir);
        let prov = dir.join("rr3-provision.toml");
        std::fs::write(&prov, RR3_VALID_PROV).unwrap();
        let a = rr3_args(&[
            "provision-image",
            "--target",
            target,
            "--image",
            img.to_str().unwrap(),
            "--from",
            prov.to_str().unwrap(),
            "--json",
        ]);
        let v: serde_json::Value = serde_json::from_str(&rr3_cmd_prov_img(&a).unwrap()).unwrap();
        assert_eq!(v["fs"], "vfat-mbr", "{target}");
        assert_eq!(v["readback"], true, "{target}");
    }
}
