// SPDX-License-Identifier: Apache-2.0
//! deb 面：control/postinst 文本与 dpkg-deb 出包。

use super::*;

/// 发版维护者标识缺省值：`.invalid` 是 RFC 2606 保留域，源码仓不写个人/单位
/// 身份；发行方用 [`RR3_DEB_MAINTAINER_ENV`] 覆盖（debian/control 的必填字段
/// 不能空，缺省必须是可解析的合法地址）。
pub(super) const RR3_DEB_MAINTAINER: &str =
    "RockRobot3 Maintainers <maintainers@rockrobot3.invalid>";
/// 维护者覆盖环境变量（发版流水线注入真实身份，源码零泄漏）。
pub(super) const RR3_DEB_MAINTAINER_ENV: &str = "RR3_DEB_MAINTAINER";

/// control 字段形制门：版本仅 Debian 允许字符（无空白/换行），维护者禁控制字符。
pub(super) fn rr3_meta_ok(ver: &str, maint: &str) -> bool {
    !ver.is_empty()
        & ver.bytes().all(|b| {
            matches!(
                b,
                b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'.' | b'+' | b'~' | b':' | b'-'
            )
        })
        & !maint.is_empty()
        & !maint.chars().any(char::is_control)
}

/// control 文本（字段序按 dpkg 惯例）；版本/维护者形制非法即点名拒（防字段注入）。
pub(super) fn rr3_control_text(arch: &str) -> Result<String, String> {
    let maintainer = std::env::var(RR3_DEB_MAINTAINER_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| RR3_DEB_MAINTAINER.to_string());
    let version = rr3_deb_version();
    if !rr3_meta_ok(&version, &maintainer) {
        return Err(format!(
            "control 字段形制非法（Version「{version}」须非空且仅 0-9A-Za-z.+~:-；Maintainer「{maintainer}」禁空/控制字符/换行）"
        ));
    }
    Ok(format!(
        "Package: {RR3_DEB_PACKAGE}\nVersion: {version}\nSection: net\nPriority: optional\nArchitecture: {arch}\nMaintainer: {maintainer}\nDescription: RockRobot3 运行时 payload（rrd + 模块 + systemd 单元，发行版快路轨）\n"
    ))
}

/// postinst：systemd 在位才 enable——容器冒烟里 dpkg -i 时没有 systemd，不得因此失败。
/// enable 不带 --now：启动时机归 systemd 策略，装机脚本不擅自拉起守护。
///
/// 板级资产（`rock3-base/os/distro/boards/<profile>/etc/**` 随包）在这里落 /etc：
/// `etc/systemd/**` 归包管、每次覆盖；其余件只铺缺失，绝不覆盖现场配置
/// （/etc/asound.conf 这类全局配置可能与用户既有音轨共存）。
pub(super) fn rr3_postinst_text(profile: &str) -> String {
    format!(
        "#!/bin/sh\n# RockRobot3 deb 后置脚本（rr3-pack 生成，profile={profile}）\n\
         # 运维计数持久化目录（RR3_DATA_DIR，0.0.6 批E' R3：unit 注入同名环境变量，\n\
         # 缺目录时 rrd 回写建 tmp 失败、boots 每次开机重置）\n\
         mkdir -p /var/lib/rockrobot3\nchmod 755 /var/lib/rockrobot3\nchown root:root /var/lib/rockrobot3\n\
         # 日志留存（批924，#32 发行版轨 B 对称）：journald 缺省 volatile（/var/log/journal\n\
         # 不存在即内存态），rrd 横幅/早期失败/WatchdogSec 重启记录掉电即失——建持久\n\
         # 目录 + drop-in（Storage=persistent、SystemMaxUse=200M 防吃满盘），与出厂轨\n\
         # /data/rr3/logs 对称（两轨同一留存语义，观测面故障不阻断启动——mkdir/落盘\n\
         # 失败不拒包）。group 存在性随镜像（Debian 13 自带 systemd-journal 组）。\n\
         if install -d -m 2755 -o root -g systemd-journal /var/log/journal 2>/dev/null || mkdir -p /var/log/journal; then\n\
         install -D -m 644 /dev/stdin /etc/systemd/journald.conf.d/rockrobot3.conf <<'EOF3'\n\
         [Journal]\nStorage=persistent\nSystemMaxUse=200M\nEOF3\n\
         fi\n\
         # ctl socket 属主组（0.0.6 批F5b R12，ADR-0010 权限模型增补）：rrd bind 后\n\
         # chmod 0o660 + chgrp 到本组，运维用户装机现场入组（deb 不动用户）\n\
         addgroup --system rockrobot3 2>/dev/null || true\n\
         # 面板令牌（S35）：缺失时生成 32 字节随机 hex，0600；已有不覆盖（幂等）\n\
         if [ ! -s /etc/rockrobot3/panel-token ]; then\n\
         mkdir -p /etc/rockrobot3\n\
         chmod 755 /etc/rockrobot3\n\
         head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \\n' > /etc/rockrobot3/panel-token\n\
         chmod 600 /etc/rockrobot3/panel-token\n\
         chown root:root /etc/rockrobot3/panel-token\n\
         fi\n\
         # 板级资产：systemd 段归包管覆盖，其余 /etc 件只铺缺失件\n\
         B=/usr/lib/rockrobot3/boards/{profile}\n\
         if [ -d \"$B/etc\" ]; then\n\
         (cd \"$B\" && find etc -type f) | while IFS= read -r f; do\n\
         rel=${{f#etc/}}; t=/etc/$rel\n\
         case \"$f\" in etc/systemd/*) install -D -m 644 \"$B/$f\" \"$t\" ;;\n\
         *) [ -e \"$t\" ] || install -D -m 644 \"$B/$f\" \"$t\" ;;\n\
         esac\n\
         done\n\
         fi\n\
         if [ -d /run/systemd/system ]; then\n    systemctl daemon-reload 2>/dev/null || true\n    systemctl enable rrd.service\nfi\n"
    )
}

/// postinst 必须可执行否则 dpkg 不跑它。staging 在 Unix 上落，权限语义也只对 Unix 有意义。
#[cfg(unix)]
pub(super) fn rr3_make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
}
#[cfg(not(unix))]
pub(super) fn rr3_make_executable(_p: &Path) {}

/// 崩溃快照脚本（批925，#32 发行版轨 C 对称）：systemd `ExecStopPost` 在停止
/// 路径总跑——`SERVICE_RESULT` 非 success（崩溃 / WatchdogSec 判死 / kill）时
/// 把 rrd 日志目录收一份到持久快照位（固定名 latest，旧份先删 = 保留最近一份；
/// 稳态不写闪存）。正常 stop/reboot（success）不快照——与出厂轨守护壳的 C
/// 方案同语义（批921），机制住脚本、策略住 unit 挂点与快照位路径。
pub(super) fn rr3_snap_text() -> &'static str {
    "#!/bin/sh\n\
     # RockRobot3 崩溃快照（rr3-pack 生成，ExecStopPost 挂点）：非 success 停止\n\
     # 时收 rrd 日志目录一份（/var/lib/rockrobot3/crash/latest，旧份先删）。\n\
     # 观测面故障（快照位不可写/复制失败）只点名不抛——不阻断 systemd 收尾。\n\
     set -u\n\
     [ \"${SERVICE_RESULT:-success}\" = success ] && exit 0\n\
     src=/var/run/rock3-ipc.sock.log\n\
     dir=/var/lib/rockrobot3/crash\n\
     [ -d \"$src\" ] || exit 0\n\
     mkdir -p \"$dir\" 2>/dev/null || { echo \"rr3-crash-snapshot: 快照位不可建 ${dir}\" >&2; exit 0; }\n\
     rm -rf \"${dir:?}/latest\" 2>/dev/null || true\n\
     if cp -r \"$src\" \"$dir/latest\" 2>/dev/null; then\n\
         echo \"rr3-crash-snapshot: 崩溃快照已钉（result=${SERVICE_RESULT}，保留最近一份）\"\n\
     else\n\
         echo \"rr3-crash-snapshot: 复制失败 ${src} —— 本轮现场不落盘\" >&2\n\
     fi\n\
     exit 0\n"
}

/// dpkg-deb 出包。缺席给可操作的指引（macOS 本机没有 dpkg 是常态，不是故障）。
pub(super) fn rr3_build_deb(stage: &Path, out: &Path) -> Result<(), String> {
    let outp = rr3_dpkg_build(stage, out)?;
    if !outp.status.success() {
        return Err(rr3_deb_fail(&outp.stderr));
    }
    Ok(())
}

/// dpkg-deb 失败文案（stderr 原样带回）。
fn rr3_deb_fail(stderr: &[u8]) -> String {
    format!("dpkg-deb 失败: {}", String::from_utf8_lossy(stderr))
}

/// 可用性检查 + 调 dpkg-deb 出包（失败文案带 stderr）。
fn rr3_dpkg_build(stage: &Path, out: &Path) -> Result<std::process::Output, String> {
    rr3_dpkg_ready()?;
    Command::new("dpkg-deb")
        .args(["--root-owner-group", "--build"])
        .arg(stage)
        .arg(out)
        .output()
        .map_err(|e| format!("调 dpkg-deb 失败: {e}"))
}

/// dpkg-deb 可用性（缺席给可操作指引）。
fn rr3_dpkg_ready() -> Result<(), String> {
    if Command::new("dpkg-deb").arg("--version").output().is_err() {
        return Err(
            "dpkg-deb 不可用（本机多半没装 dpkg）：用 --stage-only 只出 staging 树，真装交给 CI distro-smoke 容器"
                .to_string(),
        );
    }
    Ok(())
}
