// SPDX-License-Identifier: Apache-2.0
//! 装配单参数化与打包预验单测（自 tests.rs 同判据抽出，判据不变）。
//!
//! 覆盖 0.0.5 批K 的 `--profile` 正/反例、基-25 真值集缺册反例，以及
//! “打包按装载同判据预验”的坏装配单拒绝面。

use std::fs;

use super::{cfg_of, fixture, DISTRO_PROFILE, ESP32_MINI_PROFILE};
use crate::{rr3_print_slots, rr3_stage};

// 指定机型装配单及其随装件的仓储侧铺料（--profile 正例前置）
fn seed_named_profile(repo: &std::path::Path) {
    fs::create_dir_all(repo.join("rock3-profiles/variants")).unwrap();
    fs::write(
        repo.join("rock3-profiles/variants/esp32-mini.toml"),
        ESP32_MINI_PROFILE,
    )
    .unwrap();
    // chip 选册的平台事实表随 --profile 机型（基-25 清单成员）
    fs::write(
        repo.join("rock3-hardware/soc/esp32.toml"),
        "# platform esp32\n",
    )
    .unwrap();
    // 机型接线档随 --profile 同名落位（基-25 清单成员）
    fs::create_dir_all(repo.join("rock3-hardware/machines")).unwrap();
    fs::write(
        repo.join("rock3-hardware/machines/esp32-mini.toml"),
        "# esp32-mini 接线档\n",
    )
    .unwrap();
    // 轴档案目录在则整目录随装（基-25 清单 dirs 成员，rtos 机型）
    fs::create_dir_all(repo.join("rock3-hardware/machines/axis")).unwrap();
    fs::write(
        repo.join("rock3-hardware/machines/axis/esp32-mini-pan.toml"),
        "# pan\n",
    )
    .unwrap();
    fs::write(
        repo.join("rock3-hardware/machines/axis/esp32-mini-tilt.toml"),
        "# tilt\n",
    )
    .unwrap();
}

// 指定机型装机位落位与 distro 不夹带的断言面（--profile 正例）
fn check_named_stage(stage: &std::path::Path) {
    assert_eq!(
        fs::read_to_string(stage.join("usr/lib/rockrobot3/profiles/variants/esp32-mini.toml"))
            .unwrap(),
        ESP32_MINI_PROFILE,
        "指定机型装配单零改写落位"
    );
    assert_eq!(
        fs::read_to_string(stage.join("usr/lib/rockrobot3/hardware/soc/esp32.toml")).unwrap(),
        "# platform esp32\n",
        "平台事实表按机型 chip 选册随包（基-25）"
    );
    assert_eq!(
        fs::read_to_string(stage.join("usr/lib/rockrobot3/hardware/machines/esp32-mini.toml"))
            .unwrap(),
        "# esp32-mini 接线档\n",
        "指定机型接线档落同名装机位（装载推导同布局）"
    );
    assert_eq!(
        fs::read_to_string(
            stage.join("usr/lib/rockrobot3/hardware/machines/axis/esp32-mini-pan.toml")
        )
        .unwrap(),
        "# pan\n",
        "轴档案目录在则整目录随装（基-25 清单 dirs 成员）"
    );
    assert!(stage
        .join("usr/lib/rockrobot3/hardware/machines/axis/esp32-mini-tilt.toml")
        .is_file());
    // deb 只装 --profile 指的那一份装配单/接线档，不顺手带上 distro
    assert!(!stage
        .join("usr/lib/rockrobot3/profiles/variants/distro.toml")
        .exists());
    assert!(!stage
        .join("usr/lib/rockrobot3/hardware/machines/distro.toml")
        .exists());
    // rrd.service ExecStart 的装机位随 --profile 同步改写（深挖收口 P1）：
    // 非 distro 机型出包，单元不得再指向包里不存在的 distro.toml
    let staged_unit = fs::read_to_string(stage.join("usr/lib/systemd/system/rrd.service")).unwrap();
    assert!(
        staged_unit.contains("--profile /usr/lib/rockrobot3/profiles/variants/esp32-mini.toml"),
        "ExecStart 装机位须随 --profile 改写"
    );
    assert!(
        !staged_unit.contains("rock3-profiles/variants/distro.toml"),
        "非 distro 机型的单元不得残留 distro 装机位"
    );
}

/// H4/C2（0.0.5 批K）：--profile 参数化——出包链不再只认 distro 一份装配单，
/// "换板只改装配单"在装机路径真走通（staging 去掉顶层 `rock3-` 前缀落位；
/// 缺席点名到具体机型文件，不静默回落 distro）。
#[test]
fn profile_flag_absent() {
    // 正例：--profile rock3-profiles/variants/esp32-mini.toml → 装机位 profiles/...，字节零改写
    //（真仓文本：rtos 档装配单过打包预验 = 过装载同判据，chip=esp32）
    let (payload, repo) = fixture();
    seed_named_profile(&repo);
    let (mut cfg, _) = cfg_of(&payload, &repo);
    cfg.profile = "rock3-profiles/variants/esp32-mini.toml".to_string();
    let stage = rr3_stage(&cfg).unwrap();
    check_named_stage(&stage);
    // 反例：指定机型缺席 → 点名到具体文件
    let (payload, repo) = fixture();
    let (mut cfg, _) = cfg_of(&payload, &repo);
    cfg.profile = "rock3-profiles/variants/esp32-mini.toml".to_string();
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(e.contains("esp32-mini.toml"), "{e}");
}

/// 基-25 清单判等反例面：平台事实表缺席 → 打包拒出包并点名册位（清单真值 =
/// rrd rr3_truth_set，打包面不自带第二份清单）。
#[test]
fn stage_refuses_miss() {
    let (payload, repo) = fixture();
    fs::remove_file(repo.join("rock3-hardware/soc/rk3566.toml")).unwrap();
    let (cfg, _) = cfg_of(&payload, &repo);
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(e.contains("真值集缺册"), "{e}");
    assert!(e.contains("rock3-hardware/soc/rk3566.toml"), "{e}");
}

/// 基-25 打包预验判据（与装载同判据单点）：装配单坏形 → 拒出包，出包时红早于
/// 装机 boot 红（块-15：装载必需件缺席而装机验证全绿才是最贵的洞）。
#[test]
fn stage_rej_criteria() {
    let (payload, repo) = fixture();
    let bad = DISTRO_PROFILE.replace(
        &format!("schema_version = {}", 5),
        &format!("schema_version = {}", 99),
    );
    assert_ne!(bad, DISTRO_PROFILE, "替换须命中（schema_version 行在册）");
    fs::write(repo.join("rock3-profiles/variants/distro.toml"), bad).unwrap();
    let (cfg, _) = cfg_of(&payload, &repo);
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(e.contains("预验失败"), "{e}");
    assert!(e.contains("schema_version"), "{e}");
}

/// 真仓 S3 档真值集：八名成员文件与 axis 目录必须全在树（批140 结论的机械钉）。
/// 打包面不自带第二份清单——本用例走 rrd 的 `rr3_truth_set` 单点，S3 档
/// （批117 补齐接线档与双轴档）一旦缺件，`--profile esp32s3-mini` 出包即在此先红。
#[test]
fn s3_truth_members_exist() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let text = fs::read_to_string(repo.join("rock3-profiles/products/esp32s3-mini.toml"))
        .expect("rock3-profiles/products/esp32s3-mini.toml 必须在树");
    let p = rrd::profile::rr3_profile_parse(&text).expect("esp32s3-mini 必须可解析");
    let t = rrd::profile::rr3_truth_set(
        &p,
        "rock3-profiles/products/esp32s3-mini.toml",
        "esp32s3-mini",
    );
    for rel in &t.files {
        assert!(repo.join(rel).is_file(), "真值集成员不在树: {rel}");
    }
    for rel in &t.dirs {
        assert!(repo.join(rel).is_dir(), "真值集目录不在树: {rel}");
    }
}

/// `--profile` 悬空（给了开关没给值/后跟开关）须点名拒，不得静默回落缺省
/// distro 装配单读出另一份槽位清单。
#[test]
fn print_slots_dangling_profile_rejected() {
    let (_payload, repo) = fixture();
    for tail in [vec!["--profile"], vec!["--profile", ""]] {
        let mut args = vec![
            "--print-slots".to_string(),
            "--repo".to_string(),
            repo.display().to_string(),
        ];
        args.extend(tail.iter().map(|s| s.to_string()));
        let e = rr3_print_slots(&args).unwrap_err();
        assert!(
            e.contains("--profile 缺参数值"),
            "悬空 --profile 不得回落 distro: {e}"
        );
    }
}

/// `--arch` 须为 Debian 架构名形制：换行/空白/大写等一律点名拒，防 control
/// 字段注入与畸形包。
#[test]
fn arch_bad_shape_rejected() {
    let v = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let e = crate::rr3_pack_parse(&v(&[
        "--payload",
        "p",
        "--repo",
        "r",
        "--out",
        "o.deb",
        "--arch",
        "arm64\nDepends: x",
    ]))
    .unwrap_err();
    assert!(e.contains("--arch 形制非法"), "架构名不得夹换行: {e}");
    let e = crate::rr3_pack_parse(&v(&[
        "--payload",
        "p",
        "--repo",
        "r",
        "--out",
        "o.deb",
        "--arch",
        "ARM64",
    ]))
    .unwrap_err();
    assert!(e.contains("--arch 形制非法"), "架构名须小写: {e}");
    let cfg = crate::rr3_pack_parse(&v(&[
        "--payload",
        "p",
        "--repo",
        "r",
        "--out",
        "o.deb",
        "--arch",
        "riscv64",
    ]))
    .unwrap();
    assert_eq!(cfg.arch, "riscv64");
}

/// control 字段形制门：版本/维护者来自环境变量，换行/空白/控制字符一律拒，
/// 防 DEBIAN/control 字段注入（与 --arch 同族）。
#[test]
fn control_meta_shape() {
    let ok = crate::deb::rr3_meta_ok;
    let m = "RockRobot3 Maintainers <maintainers@rockrobot3.invalid>";
    assert!(ok("0.0.8", m));
    assert!(ok("1:0.0.8-1+git~a", m));
    assert!(!ok("0.0.8\nDepends: x", m), "版本夹换行须拒");
    assert!(!ok("0.0.8 ", m), "版本夹空白须拒");
    assert!(!ok("", m), "空版本须拒");
    assert!(!ok("0.0.8", "x\nDepends: y"), "维护者夹换行须拒");
    assert!(!ok("0.0.8", "x\t\u{7}"), "维护者夹控制字符须拒");
    assert!(!ok("0.0.8", ""), "空维护者须拒");
}

/// `--profile` 须为字母数字与 `. _ - /` 形制：换行/空格可注入 `rrd.service`
/// 的 `ExecStart` 行（拆参数或注入单元指令），一律点名拒。
#[test]
fn profile_bad_shape_rejected() {
    let v = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    for bad in [
        "rock3-profiles/variants/distro.toml\nExecStartPre=/bin/sh",
        "rock3-profiles/variants/distro copy.toml",
        "rock3-profiles/variants/distro;rm.toml",
    ] {
        let e = crate::rr3_pack_parse(&v(&[
            "--payload",
            "p",
            "--repo",
            "r",
            "--out",
            "o.deb",
            "--profile",
            bad,
        ]))
        .unwrap_err();
        assert!(
            e.contains("--profile 形制非法"),
            "非法字符须拒 {bad:?}: {e}"
        );
    }
    let cfg = crate::rr3_pack_parse(&v(&[
        "--payload",
        "p",
        "--repo",
        "r",
        "--out",
        "o.deb",
        "--profile",
        "rock3-profiles/products/esp32s3-mini.toml",
    ]))
    .unwrap();
    assert_eq!(cfg.profile, "rock3-profiles/products/esp32s3-mini.toml");
}

/// 打包源路径不跟随符号链接：注入 bin / 仓内 config 是链接时按缺席点名拒，
/// 板级资产目录是链接时静默跳过（不把链接目标内容打进包）。
#[test]
fn symlink_sources_not_followed() {
    use std::os::unix::fs::symlink;
    let (payload, repo) = fixture();
    let outside = payload.parent().unwrap().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("bin"), "evil-bin").unwrap();
    fs::write(outside.join("config.toml"), "[evil]\n").unwrap();
    let (cfg, _) = cfg_of(&payload, &repo);
    let bin = payload.join("rr3-modules/rr3-act/bin");
    fs::remove_file(&bin).unwrap();
    symlink(outside.join("bin"), &bin).unwrap();
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(e.contains("rr3-act") && e.contains("bin"), "{e}");
    fs::remove_file(&bin).unwrap();
    fs::write(&bin, "rr3-act-bin").unwrap();
    let cfgp = repo.join("rock3-modules/rr3-act/config.toml");
    fs::remove_file(&cfgp).unwrap();
    symlink(outside.join("config.toml"), &cfgp).unwrap();
    let e = rr3_stage(&cfg).unwrap_err();
    assert!(e.contains("config.toml"), "{e}");
    fs::remove_file(&cfgp).unwrap();
    fs::write(&cfgp, "[x]\n").unwrap();
    let out_board = outside.join("board-etc");
    fs::create_dir_all(out_board.join("etc")).unwrap();
    fs::write(out_board.join("etc/asound.conf"), "evil\n").unwrap();
    let bsrc = repo.join("rock3-base/os/distro/boards");
    fs::create_dir_all(&bsrc).unwrap();
    symlink(&out_board, bsrc.join("distro")).unwrap();
    let stage = rr3_stage(&cfg).unwrap();
    assert!(
        !stage
            .join("usr/lib/rockrobot3/boards/distro/etc/asound.conf")
            .exists(),
        "板级资产符号链接不得跟随随装"
    );
}
