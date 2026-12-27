// SPDX-License-Identifier: Apache-2.0
//! 块设备写盘面测试（探测/系统盘拒/固定盘拒/偏移边界）；夹具与顶层测试共用
//! `super::rr3_tmp`/`rr3_contract_doc` 等。

use super::*;

fn rr3_btmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr3-block-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn rr3_fake(root: &Path, name: &str, sectors: u64, removable: bool) -> (PathBuf, PathBuf, PathBuf) {
    let dev = root.join(name);
    let sys = root.join("sys").join(name);
    std::fs::create_dir_all(sys.join("queue")).unwrap();
    std::fs::write(sys.join("size"), format!("{sectors}\n")).unwrap();
    std::fs::write(sys.join("queue/logical_block_size"), "512\n").unwrap();
    std::fs::write(sys.join("removable"), if removable { "1\n" } else { "0\n" }).unwrap();
    std::fs::write(&dev, vec![0xAAu8; (sectors * 512) as usize]).unwrap();
    let mounts = root.join("mounts");
    std::fs::write(&mounts, "/dev/mmcblk0p2 / ext4 rw 0 0\n").unwrap();
    (dev, root.join("sys"), mounts)
}

fn rr3_view<'a>(sys: &'a Path, mounts: &'a Path) -> Rr3SysView<'a> {
    let root = mounts.parent().unwrap();
    Rr3SysView {
        sys_root: sys,
        mounts,
        mountinfo: Box::leak(root.join("mountinfo").into_boxed_path()),
        dev_block: Box::leak(root.join("dev/block").into_boxed_path()),
    }
}

#[test]
fn block_contract() {
    let doc = rr3_contract_doc().unwrap();
    let b = doc.get("block").and_then(|v| v.as_table()).unwrap();
    assert_eq!(
        b.get("refuse_system_disk").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        b.get("require_removable").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        b.get("require_confirm").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        b.get("chunk_bytes").and_then(|v| v.as_integer()),
        Some(RR3_CHUNK_BYTES as i64)
    );
    assert_eq!(
        b.get("verify_readback").and_then(|v| v.as_bool()),
        Some(true)
    );
}

#[test]
fn block_names() {
    assert_eq!(rr3_base_name(Path::new("/dev/sda1")), "sda");
    assert_eq!(rr3_base_name(Path::new("/dev/sda")), "sda");
    assert_eq!(rr3_base_name(Path::new("/dev/mmcblk0p2")), "mmcblk0");
    assert_eq!(rr3_base_name(Path::new("/dev/mmcblk0")), "mmcblk0");
    assert_eq!(rr3_base_name(Path::new("/dev/nvme0n1p3")), "nvme0n1");
    assert_eq!(rr3_base_name(Path::new("/dev/nvme0n1")), "nvme0n1");
    assert_eq!(rr3_base_name(Path::new("/dev/loop0")), "loop0");
    assert_eq!(rr3_base_name(Path::new("/dev/loop0p1")), "loop0");
}

#[test]
fn block_write() {
    let root = rr3_btmp("write");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert_eq!(info.size, 4096);
    assert!(info.removable && !info.system);
    assert!(
        rr3_dev_meta(&dev).is_some()
            && rr3_dev_meta(&root).is_none()
            && rr3_dev_meta(&root.join("nope")).is_none()
    );
    let img = root.join("app.bin");
    let data: Vec<u8> = (0..100u8).collect();
    std::fs::write(&img, &data).unwrap();
    let (sha, len) = rr3_block_write(&info, &img, 0, false, true).unwrap();
    assert_eq!(len, 100);
    let want: String = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert_eq!(sha, want, "回执摘要须与实际写入字节同源");
    let back = std::fs::read(&dev).unwrap();
    assert_eq!(&back[..100], &data[..]);
    assert_eq!(back[100], 0xAA);
}

#[cfg(unix)]
#[test]
fn block_dev_root_resolves_system() {
    let root = rr3_btmp("devroot");
    let (dev, sys, mounts) = rr3_fake(&root, "mmcblk0p2", 8, true);
    std::fs::write(&mounts, "/dev/root / ext4 rw 0 0\n").unwrap();
    let mi = root.join("mountinfo");
    std::fs::write(&mi, "36 29 179:2 / / rw,relatime - ext4 /dev/root rw\n").unwrap();
    let db = root.join("dev/block");
    std::fs::create_dir_all(&db).unwrap();
    std::os::unix::fs::symlink("../../devices/mmcblk0/mmcblk0p2", db.join("179:2")).unwrap();
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert!(
        info.system,
        "挂载源 /dev/root 须经 mountinfo 主次号反查为系统盘"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn block_refuse_sys() {
    let root = rr3_btmp("system");
    let (dev, sys, mounts) = rr3_fake(&root, "mmcblk0p2", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert!(info.system);
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let before = std::fs::read(&dev).unwrap();
    let e = rr3_block_write(&info, &img, 0, true, true).unwrap_err();
    assert_eq!(e.code, RR3_PERMISSION);
    assert_eq!(std::fs::read(&dev).unwrap(), before);
}

#[test]
fn block_refuse_fixed() {
    let root = rr3_btmp("fixed");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, false);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    assert!(!info.removable);
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let e = rr3_block_write(&info, &img, 0, false, true).unwrap_err();
    assert_eq!(e.code, RR3_PERMISSION);
    let big = root.join("big.bin");
    std::fs::write(&big, vec![1u8; 8192]).unwrap();
    let e = rr3_block_write(&info, &big, 0, true, true).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    assert_eq!(std::fs::read(&dev).unwrap(), vec![0xAAu8; 4096]);
}

#[test]
fn block_offset() {
    let root = rr3_btmp("offset");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let e = rr3_block_write(&info, &img, 4090, false, true).unwrap_err();
    assert_eq!(e.code, RR3_TARGET);
    let e = rr3_block_write(&info, &root.join("missing.bin"), 0, false, true).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
}

/// 设备经 by-id 类符号链接传入时须解析到真实设备名做 sysfs 探测与系统盘保护。
#[cfg(unix)]
#[test]
fn block_probe_by_id_symlink() {
    let root = rr3_btmp("bylink");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let link = root.join("usb-by-id-link");
    std::os::unix::fs::symlink(&dev, &link).unwrap();
    let info = rr3_block_probe(&link, &rr3_view(&sys, &mounts)).unwrap();
    assert_eq!(info.name, "sdz1");
    assert_eq!(info.path, std::fs::canonicalize(&dev).unwrap());
    assert_eq!(info.size, 4096);
    assert!(info.removable && !info.system);
}

/// 镜像为符号链接须拒：写盘面不跟链读穿目标文件（与条目1084 同口径）。
#[cfg(unix)]
#[test]
fn block_symlink_img_rejected() {
    let root = rr3_btmp("imglink");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    let victim = root.join("victim.bin");
    std::fs::write(&victim, b"untouched").unwrap();
    let link = root.join("link.bin");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let e = rr3_block_write(&info, &link, 0, false, true).unwrap_err();
    assert_eq!(e.code, RR3_FLASH);
    assert!(e.msg.contains("符号链接"), "{e:?}");
    assert_eq!(std::fs::read(&dev).unwrap(), vec![0xAAu8; 4096]);
}

/// 默认挂载表取 procfs 真文件路径（`/proc/mounts` 是符号链接，不走拒链门）。
#[test]
fn default_mounts_regular() {
    let md = std::fs::symlink_metadata(Rr3SysView::default().mounts).unwrap();
    assert!(md.file_type().is_file(), "默认挂载表须为普通文件");
}

/// 探测后设备被替换须拒写/拒擦（S49-466）：门禁核过的对象与写盘/读回对象
/// 须同一 inode，不能在 gate 后按路径重开被换掉的设备。
#[test]
fn block_dev_swap_rejected() {
    let root = rr3_btmp("swap");
    let (dev, sys, mounts) = rr3_fake(&root, "sdz1", 8, true);
    let info = rr3_block_probe(&dev, &rr3_view(&sys, &mounts)).unwrap();
    let img = root.join("app.bin");
    std::fs::write(&img, b"payload").unwrap();
    let other = root.join("other.bin");
    std::fs::write(&other, vec![0xBBu8; 4096]).unwrap();
    std::fs::rename(&other, &dev).unwrap();
    let e = rr3_block_write(&info, &img, 0, false, true).unwrap_err();
    assert_eq!(e.code, RR3_PERMISSION);
    assert!(e.msg.contains("探测后被替换"), "{}", e.msg);
    assert_eq!(std::fs::read(&dev).unwrap(), vec![0xBBu8; 4096]);
    let e = rr3_block_erase(&info, false).unwrap_err();
    assert_eq!(e.code, RR3_PERMISSION);
    assert!(e.msg.contains("探测后被替换"), "{}", e.msg);
    assert_eq!(std::fs::read(&dev).unwrap(), vec![0xBBu8; 4096]);
    #[cfg(unix)]
    {
        let victim = root.join("victim.bin");
        std::fs::write(&victim, b"untouched").unwrap();
        std::fs::remove_file(&dev).unwrap();
        std::os::unix::fs::symlink(&victim, &dev).unwrap();
        let e = rr3_block_write(&info, &img, 0, false, true).unwrap_err();
        assert_eq!(e.code, RR3_PERMISSION);
        assert_eq!(std::fs::read(&victim).unwrap(), b"untouched");
    }
}
