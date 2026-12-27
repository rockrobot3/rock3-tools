// SPDX-License-Identifier: Apache-2.0
//! 块设备烧录适配测试（S45-2）：假 sysfs/设备文件覆盖写入、系统盘拒绝与确认门。

use super::*;
use crate::args::rr3_parse;
use crate::block::Rr3SysView;
use crate::cmds::rr3_plan_make;
use crate::tests::{rr3_fixture, rr3_tmp};

#[cfg(unix)]
mod bomb;
mod tamper;

fn rr3_args(xs: &[&str]) -> Rr3Args {
    let argv: Vec<String> = xs.iter().map(|s| s.to_string()).collect();
    rr3_parse(&argv).unwrap()
}

fn rr3_view(dir: &Path, removable: bool) -> (Rr3SysView<'static>, PathBuf) {
    let sys = dir.join("sys");
    let dev = dir.join("sdz");
    std::fs::create_dir_all(sys.join("sdz/queue")).unwrap();
    std::fs::write(&dev, vec![0u8; 8192]).unwrap();
    std::fs::write(sys.join("sdz/size"), "16\n").unwrap();
    std::fs::write(sys.join("sdz/queue/logical_block_size"), "512\n").unwrap();
    std::fs::write(
        sys.join("sdz/removable"),
        if removable { "1\n" } else { "0\n" },
    )
    .unwrap();
    let mounts = dir.join("mounts");
    std::fs::write(&mounts, "tmpfs /tmp tmpfs rw 0 0\n").unwrap();
    let view = Rr3SysView {
        sys_root: Box::leak(sys.into_boxed_path()),
        mounts: Box::leak(mounts.into_boxed_path()),
        mountinfo: Box::leak(dir.join("mountinfo").into_boxed_path()),
        dev_block: Box::leak(dir.join("dev/block").into_boxed_path()),
    };
    (view, dev)
}

/// 解压临时镜像独占建：预置符号链接须拒且不写穿目标。
#[cfg(unix)]
#[test]
fn blk_tmp_symlink_rej() {
    let dir = rr3_tmp("blktmp");
    let victim = dir.join("victim");
    std::fs::write(&victim, "untouched").unwrap();
    let out = dir.join("out.img");
    std::os::unix::fs::symlink(&victim, &out).unwrap();
    let e = rr3_blk_tmp(&out).unwrap_err();
    assert!(e.msg.contains("临时镜像创建失败"), "{e:?}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn blk_flash_verify() {
    let dir = rr3_tmp("blkflash");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let (view, dev) = rr3_view(&dir, true);
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--yes",
        "--json",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let out = rr3_blk_flash_with(&view, &p, &a).unwrap();
    assert!(out.contains("\"adapter\":\"block\""));
    assert!(out.contains("\"verify_readback\":true"));
}

#[test]
fn blk_refuse_fixed() {
    let dir = rr3_tmp("blkno");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let (view, dev) = rr3_view(&dir, false);
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--yes",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    assert_eq!(
        rr3_blk_flash_with(&view, &p, &a).unwrap_err().code,
        crate::err::RR3_PERMISSION
    );
    let a2 = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
    ]);
    let p2 = rr3_plan_make(&a2).unwrap();
    assert_eq!(
        rr3_blk_flash_with(&view, &p2, &a2).unwrap_err().code,
        RR3_USAGE
    );
}

#[test]
fn blk_k1_k3() {
    for target in ["k1", "k3"] {
        let dir = rr3_tmp(&format!("blk{target}"));
        let (mp, pubhex) = rr3_fixture(&dir, target, false);
        let (view, dev) = rr3_view(&dir, true);
        let a = rr3_args(&[
            "flash",
            "--target",
            target,
            "--artifact",
            mp.to_str().unwrap(),
            "--pubkey",
            &pubhex,
            "--device",
            dev.to_str().unwrap(),
            "--yes",
            "--json",
        ]);
        let p = rr3_plan_make(&a).unwrap();
        let out = rr3_blk_flash_with(&view, &p, &a).unwrap();
        assert!(out.contains("\"adapter\":\"block\""));
    }
}

#[test]
fn blk_recover() {
    let dir = rr3_tmp("blkrec");
    let (view, dev) = rr3_view(&dir, true);
    let img = dir.join("backup.bin");
    std::fs::write(&img, vec![7u8; 4096]).unwrap();
    let a = rr3_args(&[
        "recover",
        "--target",
        "pi4b",
        "--device",
        dev.to_str().unwrap(),
        "--from",
        img.to_str().unwrap(),
        "--yes",
        "--json",
    ]);
    let out = rr3_blk_recover_with(&view, &a).unwrap();
    assert!(out.contains("\"command\":\"recover\""));
    assert_eq!(std::fs::read(&dev).unwrap()[0], 7);
}

#[test]
fn blk_erase_guard() {
    let dir = rr3_tmp("blkerase");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let (view, dev) = rr3_view(&dir, true);
    std::fs::write(&dev, vec![0xFFu8; 8192]).unwrap();
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--mode",
        "erase",
        "--yes",
        "--json",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let out = rr3_blk_flash_with(&view, &p, &a).unwrap();
    assert!(out.contains("\"mode\":\"erase\""));
    assert!(out.contains("\"bytes\":8192"));
    assert!(std::fs::read(&dev).unwrap().iter().all(|b| *b == 0));
    let a2 = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--mode",
        "erase",
    ]);
    let p2 = rr3_plan_make(&a2).unwrap();
    assert_eq!(
        rr3_blk_flash_with(&view, &p2, &a2).unwrap_err().code,
        RR3_USAGE
    );
}

#[cfg(unix)]
#[test]
fn blk_fifo_compressed_rejected() {
    let dir = rr3_tmp("blkfifo");
    let (view, dev) = rr3_view(&dir, true);
    let fifo = dir.join("backup.bin.gz");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        return;
    }
    let a = rr3_args(&[
        "recover",
        "--target",
        "pi4b",
        "--device",
        dev.to_str().unwrap(),
        "--from",
        fifo.to_str().unwrap(),
        "--yes",
    ]);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(rr3_blk_recover_with(&view, &a));
    });
    let got = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("FIFO 压缩镜像不得阻塞解压链");
    let e = got.expect_err("FIFO 必须拒读");
    assert!(e.msg.contains("不是普通文件"), "{}", e.msg);
}

#[test]
fn blk_gzip_stream() {
    let dir = rr3_tmp("blkgz");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let gz = dir.join("app.bin.gz");
    let out = std::fs::File::create(&gz).unwrap();
    assert!(std::process::Command::new("gzip")
        .args(["-c", dir.join("app.bin").to_str().unwrap()])
        .stdout(out)
        .status()
        .unwrap()
        .success());
    let gz_bytes = std::fs::read(&gz).unwrap();
    let gz_sha: String = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&gz_bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let (view, dev) = rr3_view(&dir, true);
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--yes",
        "--json",
    ]);
    let mut p = rr3_plan_make(&a).unwrap();
    p.manifest.artifacts[0].path = "app.bin.gz".into();
    p.manifest.artifacts[0].kind = "merged".into();
    p.manifest.artifacts[0].sha256 = gz_sha;
    p.manifest.artifacts[0].size = gz_bytes.len() as u64;
    let out = rr3_blk_flash_with(&view, &p, &a).unwrap();
    assert!(out.contains("\"verify_readback\":true"));
    assert_eq!(
        &std::fs::read(&dev).unwrap()[..24],
        b"rockrobot3-image-payload"
    );
}

/// 制品为符号链接须拒：块烧录与 ESP 烧录都不跟链读穿（与条目1084 同口径）。
#[cfg(unix)]
#[test]
fn blk_symlink_art_rejected() {
    let dir = rr3_tmp("blkartlink");
    let (mp, pubhex) = rr3_fixture(&dir, "pi4b", false);
    let (view, dev) = rr3_view(&dir, true);
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--device",
        dev.to_str().unwrap(),
        "--yes",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let real = dir.join("real.bin");
    std::fs::rename(dir.join("app.bin"), &real).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("app.bin")).unwrap();
    let e = rr3_blk_flash_with(&view, &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("符号链接"), "{e:?}");
    assert_eq!(std::fs::read(&dev).unwrap(), vec![0u8; 8192]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// ESP 制品为符号链接须拒：制品形制门先于点名 esptool 调用。
#[cfg(unix)]
#[test]
fn esp_symlink_art_rejected() {
    let dir = rr3_tmp("espartlink");
    let (mp, pubhex) = rr3_fixture(&dir, "esp32-s3", false);
    let a = rr3_args(&[
        "flash",
        "--target",
        "esp32-s3",
        "--artifact",
        mp.to_str().unwrap(),
        "--pubkey",
        &pubhex,
        "--port",
        "/dev/null",
        "--yes",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let real = dir.join("real.bin");
    std::fs::rename(dir.join("app.bin"), &real).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("app.bin")).unwrap();
    let e = crate::esp::rr3_esp_flash_with("true", &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_INTEGRITY);
    assert!(e.msg.contains("符号链接"), "{e:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 非磁盘镜像制品（如 distro-bundle 发布包）必须拒写块设备且零副作用：
/// 整盘烧录只认 kind=merged，防止把 tar.gz 当镜像写进 SD 卡。
#[test]
fn blk_reject_non_image_kind() {
    let dir = rr3_tmp("blkkind");
    let (mp, _) = rr3_fixture(&dir, "pi4b", false);
    let text = std::fs::read_to_string(&mp)
        .unwrap()
        .replace("kind = \"merged\"", "kind = \"distro-bundle\"");
    std::fs::write(&mp, text).unwrap();
    let (view, dev) = rr3_view(&dir, true);
    let a = rr3_args(&[
        "flash",
        "--target",
        "pi4b",
        "--artifact",
        mp.to_str().unwrap(),
        "--insecure-skip-verify",
        "--device",
        dev.to_str().unwrap(),
        "--yes",
    ]);
    let p = rr3_plan_make(&a).unwrap();
    let e = rr3_blk_flash_with(&view, &p, &a).unwrap_err();
    assert_eq!(e.code, RR3_MANIFEST);
    assert!(
        e.msg.contains("kind=merged") && e.msg.contains("distro-bundle"),
        "{e:?}"
    );
    assert_eq!(
        std::fs::read(&dev).unwrap(),
        vec![0u8; 8192],
        "拒写零副作用"
    );
}
