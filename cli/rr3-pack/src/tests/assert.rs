// SPDX-License-Identifier: Apache-2.0
//! 装配产物断言助手（批895 自 `tests.rs` 按职责拆出）：二进制注入位、真值件、
//! systemd 单元与模块树/载荷面。各 stage 用例共用，故独立成册。

use super::*;
/// 三枚二进制注入位（usr/bin）。
pub(super) fn assert_bins(stage: &std::path::Path) {
    assert_eq!(
        fs::read_to_string(stage.join("usr/bin/rrd")).unwrap(),
        "rrd-bin-bytes"
    );
    assert_eq!(
        fs::read_to_string(stage.join("usr/bin/rr3-ctl")).unwrap(),
        "ctl-bin-bytes"
    );
    assert_eq!(
        fs::read_to_string(stage.join("usr/bin/rr3-ota-ctl")).unwrap(),
        "ota-ctl-bin-bytes"
    );
}

/// 数据真值位零改写：装配单/契约、平台事实表按 chip 选册、接线档落装机位。
pub(super) fn assert_truth(root: &std::path::Path) {
    assert_eq!(
        fs::read_to_string(root.join("profiles/variants/distro.toml")).unwrap(),
        DISTRO_PROFILE
    );
    assert_eq!(
        fs::read_to_string(root.join("contracts/capability/slots.toml")).unwrap(),
        "# slots\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("contracts/capability/roles.toml")).unwrap(),
        "# roles\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("contracts/capability/devices.toml")).unwrap(),
        "# devices\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("hardware/soc/rk3566.toml")).unwrap(),
        "# platform rk3566\n",
        "平台事实表按装配单 [platform].chip 选册随包（基-25）"
    );
    assert_eq!(
        fs::read_to_string(root.join("hardware/machines/distro.toml")).unwrap(),
        "# wiring\n",
        "接线档落装机位 hardware/machines/<机型>.toml（装载推导同布局）"
    );
    assert!(!root.join("hardware/machines/axis").exists());
}

/// systemd 单元 + control + postinst（数据目录与 ctl 属组幂等建组）。
pub(super) fn assert_service(stage: &std::path::Path) {
    assert_eq!(
        fs::read_to_string(stage.join("usr/lib/systemd/system/rrd.service")).unwrap(),
        RR3_SERVICE_UNIT
    );
    let control = fs::read_to_string(stage.join("DEBIAN/control")).unwrap();
    assert!(control.contains("Package: rockrobot3"));
    assert!(control.contains(&format!("Version: {}", RR3_PRODUCT_VERSION.trim())));
    assert!(control.contains("Architecture: arm64"));
    let postinst = fs::read_to_string(stage.join("DEBIAN/postinst")).unwrap();
    assert!(postinst.starts_with("#!/bin/sh"));
    assert!(postinst.contains("systemctl enable rrd.service"));
    // 计数持久化目录（0.0.6 批E' R3）：postinst 建目录，与 unit 的 RR3_DATA_DIR 同路径
    assert!(postinst.contains("mkdir -p /var/lib/rockrobot3"));
    assert!(postinst.contains("chown root:root /var/lib/rockrobot3"));
    // ctl socket 属主组（0.0.6 批F5b R12）：幂等建组（组在位不报错），与
    // rrd daemon 的 chgrp 组名同字面
    assert!(postinst.contains("addgroup --system rockrobot3 2>/dev/null || true"));
    assert!(postinst.contains("/etc/rockrobot3/panel-token"));
    assert!(postinst.contains("chmod 600 /etc/rockrobot3/panel-token"));
}

/// 模块位：entry 改写为装机绝对路径，其余字节零差异；bin 按 entry 落位；config 随包。
pub(super) fn assert_modules(root: &std::path::Path, payload: &std::path::Path) {
    let staged_manifest = fs::read_to_string(root.join("modules/rr3-act/module.toml")).unwrap();
    let facts = rr3_manifest_parse(&staged_manifest).unwrap();
    assert_eq!(facts.entry, "/usr/lib/rockrobot3/modules/rr3-act/rr3-act");
    let src = fs::read_to_string(payload.join("rr3-modules/rr3-act/manifest.toml")).unwrap();
    let expect = src.replace(
        "entry = \"rr3-act\"",
        "entry = \"/usr/lib/rockrobot3/modules/rr3-act/rr3-act\"",
    );
    assert_eq!(staged_manifest, expect, "除 entry 值外必须字节一致");
    assert_eq!(
        fs::read_to_string(root.join("modules/rr3-act/rr3-act")).unwrap(),
        "rr3-act-bin"
    );
    assert!(root.join("modules/rr3-act/config.toml").is_file());
    assert!(root.join("modules/rr3-connect/rr3-connect").is_file());
}
