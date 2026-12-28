#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# pack-arm64 —— 真板部署出包链（0.0.6 批B，方案 Q3 裁定：宿主交叉 + 板上出包）。
#
# 三步：①交叉编译（musl 静态 + rust-lld，零外部工具链——macOS 本机无 aarch64 glibc
# sysroot，brew 又是 Tier 3 无 bottle；musl std 自带完整 libc，产物全静态，树上
# 零依赖直接跑，即 ADR-0013 裁定 2"静态二进制集"的精神）；②注入产物装配
# （两轨同源约定 rr3-modules/<name>/{bin,manifest.toml}，与 CI distro-smoke ③ 同一口径，
# 不互抄装配）；③rr3-pack --stage-only（staging deb 布局树，rr3-pack 本机跑）。
#
# 真装不在这里：staging 树 scp 到板 → 板上 dpkg-deb --build + dpkg -i（Raspberry Pi OS
# 自带 dpkg-deb）→ 巡检——步骤见 rock3-base/os/distro/boards/raspberry-pi-64.md。
# 与 CI distro-smoke 的分工：那边容器内 x86 本机构建真装 deb（结构验证），
# 本脚本宿主交叉出 arm64 staging（真板部署用）——两者共用 rr3-pack 与注入约定。
# 机型选择：RR3_PROFILE=<name>（缺省 distro）；Pi 单板全链用 RR3_PROFILE=pi4b-solo。
set -euo pipefail

# 意外退出必须可归因（批307）：`set -e` 下的裸命令失败只剩退出码；载体脚本统一
# 装 ERR trap 点名命令与行号（约定见 rock3-tools/deploy/README.md）。
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}）" >&2' ERR

here="$(cd "$(dirname "$0")" && pwd)" # 脚本目录绝对化（cd 后相对 $0 不再可解）
cd "$here/../.." # 仓根

# 模块清单取仓内真值（rock3-modules/rr3-*/module.toml）；空清单即失败。
. ci/lib/runtime-members.sh
mods=$(rr3_modules .) || {
  echo "FAIL  仓内没有任何 rock3-modules/rr3-*/module.toml（模块清单真值缺席）" >&2
  exit 2
}

TARGET=aarch64-unknown-linux-musl
PROFILE="${RR3_PROFILE:-distro}"
# 档位名 → 仓根相对装配单路径（ADR-0034：rock3-profiles/<kind>/<name>.toml；兼容平铺）。
# rr3-pack --profile 要这条相对路径，staging 也按它落位。
PROFILE_REL=""
for cand in "rock3-profiles/$PROFILE.toml" rock3-profiles/*/"$PROFILE.toml"; do
  if [ -f "$cand" ]; then
    PROFILE_REL="$cand"
    break
  fi
done
if [ -z "$PROFILE_REL" ]; then
  echo "缺装配单 rock3-profiles/*/${PROFILE}.toml（RR3_PROFILE=${PROFILE}）" >&2
  exit 2
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/rr3-arm64-target}"
REL="$CARGO_TARGET_DIR/$TARGET/release"
OUT="${1:-/tmp/rr3-arm64-deploy}"
# 产物路径形制门（S49-490）：先解链再判源码区前缀（规范 8a）；OUT 错指 / 或仓内时
# 下方 rm -rf "$OUT/payload" 会误删或把发布树写进源码区，须在编译前拒。
OUT="$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$OUT")"
ROOT_P="$(pwd -P)"
case "$OUT" in
/ | "$ROOT_P" | "$ROOT_P"/*)
  echo "FAIL  产物路径不得写入 rock3 源码区（或 /）: $OUT" >&2
  exit 2
  ;;
esac
PAY="$OUT/payload"
# 版本单一真值：缺省读仓根 VERSION，与 rr3-pack 编译期嵌入值同源；形制统一走
# rr3_version_check（S49-490：VERSION 带后缀时 deb 拼名会与发布 tag 各说一套）。
. ci/lib/release-tag.sh
VER="${RR3_DEB_VERSION:-$(cat VERSION 2>/dev/null || true)}"
VER="$(rr3_version_check "$VER" 'RR3_DEB_VERSION/VERSION')" || exit 2
export RR3_DEB_VERSION="$VER"
RR3_PACK="$CARGO_TARGET_DIR/release/rr3-pack" # 打包器本身按宿主架构跑

echo "== ① 交叉编译（$TARGET 静态，rust-lld）=="
export RUSTFLAGS="-C linker=rust-lld"
cargo build -q --locked --release --manifest-path rock3-base/runtime/Cargo.toml --target "$TARGET" -p rrd
cargo build -q --locked --release --manifest-path rock3-tools/cli/rr3-ctl/Cargo.toml --target "$TARGET"
cargo build -q --locked --release --manifest-path rock3-base/ota/rr3-ota-ctl/Cargo.toml --target "$TARGET"
# 模块全集走 musl 静态；**brain 不在此列**——其云端客户端用 ureq+rustls(ring)，
# ring 需要 C 工具链（aarch64-linux-musl-gcc），与 alsa 同属"宿主交叉结构性不覆盖"类，
# 归板上原生构建（build-onboard.sh，同 alsa 先例）。2026-10-31 教训：本脚本曾在
# brain 还是 python 树时写死 cp pkg（dc9d6f4 迁移后腐化 17 天无人发现——部署链
# 无门禁，改 module 形态必须同批扫 rock3-tools/deploy/）。清单本身取仓内真值，新模块默认随包。
for m in $mods; do
  if [ "$m" = brain ]; then
    continue
  fi
  cargo build -q --locked --release --manifest-path "rock3-modules/rr3-$m/Cargo.toml" --target "$TARGET"
done
unset RUSTFLAGS
cargo build -q --locked --release --manifest-path rock3-tools/cli/rr3-pack/Cargo.toml # 打包器按宿主跑

echo "== ② 组装注入产物（两轨同源约定）=="
rm -rf "$PAY"
mkdir -p "$PAY/rr3-modules"
cp "$REL/rrd" "$REL/rr3-ctl" "$REL/rr3-ota-ctl" "$PAY/"
for m in $mods; do
  if [ "$m" = brain ]; then
    # brain：manifest 先落位（bin 由板上构建步 ③ 填充——build-onboard 同步源码后
    # 原生构建 brain+sense+interact 三件回填 payload）。缺 RR3_ONBOARD_HOST 时在
    # ③ 点名退出，不允许静默出"缺 brain 的 deb"（boot 队列 cognition 四格会 degraded）。
    mkdir -p "$PAY/rr3-modules/rr3-brain"
    cp rock3-modules/rr3-brain/module.toml "$PAY/rr3-modules/rr3-brain/manifest.toml"
    continue
  fi
  mkdir -p "$PAY/rr3-modules/rr3-$m"
  cp "$REL/rr3-$m" "$PAY/rr3-modules/rr3-$m/bin"
  cp "rock3-modules/rr3-$m/module.toml" "$PAY/rr3-modules/rr3-$m/manifest.toml"
done

echo "== ③ 板上原生构建（brain TLS/ring + sense/interact alsa——宿主交叉不覆盖的三件）=="
if [ -z "${RR3_ONBOARD_HOST:-}" ]; then
  echo "缺 RR3_ONBOARD_HOST（如 pi@<board-ip>）：brain/sense/interact 必须板上构建" >&2
  exit 2
fi
bash "$here/build-onboard.sh" "$RR3_ONBOARD_HOST" "$OUT" "~/rockrobot3-src" "$PROFILE"

echo "== ④ rr3-pack --stage-only（staging deb 布局树）=="
mkdir -p "$OUT"
"$RR3_PACK" --payload "$PAY" --repo "$(pwd)" --arch arm64 --profile "$PROFILE_REL" \
  --out "$OUT/rockrobot3_${VER}_arm64.deb" --stage-only

STAGE="$OUT/rockrobot3_${VER}_arm64.deb.stage"
echo "== ⑤ staging 布局断言（同 distro-smoke ⑤ 的 staging 版）=="
test -x "$STAGE/usr/bin/rrd"
test -x "$STAGE/usr/bin/rr3-ctl"
test -x "$STAGE/usr/bin/rr3-ota-ctl"
test -f "$STAGE/usr/lib/systemd/system/rrd.service"
test -f "$STAGE/usr/lib/rockrobot3/${PROFILE_REL#rock3-}"
test -f "$STAGE/usr/lib/rockrobot3/contracts/messaging/topics.toml"
test -f "$STAGE/usr/lib/rockrobot3/contracts/capability/slots.toml"
for m in $mods; do
  test -x "$STAGE/usr/lib/rockrobot3/modules/rr3-$m/rr3-$m"
  test -f "$STAGE/usr/lib/rockrobot3/modules/rr3-$m/module.toml"
  test -f "$STAGE/usr/lib/rockrobot3/modules/rr3-$m/config.toml"
done
# 板麦双通道档配置随包（2026-10-31，组合形态音频上行）：部署侧 RR3_SENSE_CONFIG
# 指到该装机路径；缺件则 sense 退回单麦默认档（视频道=1，DoA 无从判向）。
test -f "$STAGE/usr/lib/rockrobot3/modules/rr3-sense/config-esp32.toml"
# Pi 4B 单板档（W5-3 收编）：双麦形态 config、/etc/asound.conf 与 rrd drop-in
# 随包（stage 于 boards/pi4b-solo/etc，postinst 落 /etc），缺件即拒出包。
if [ "$PROFILE" = pi4b-solo ]; then
  test -f "$STAGE/usr/lib/rockrobot3/modules/rr3-sense/config-pi4b.toml"
  test -f "$STAGE/usr/lib/rockrobot3/boards/pi4b-solo/etc/asound.conf"
  test -f "$STAGE/usr/lib/rockrobot3/boards/pi4b-solo/etc/systemd/system/rrd.service.d/pi4b-solo.conf"
fi
file "$STAGE/usr/bin/rrd" | grep -q "ELF 64-bit.*ARM aarch64.*statically linked" # 真板产物体检

echo "staging 树就绪: $STAGE"
echo "传板真装三步: scp -r '$STAGE' 板:~/stage && 板上 dpkg-deb --build ~/stage ./rockrobot3_${VER}_arm64.deb && sudo dpkg -i ./rockrobot3_${VER}_arm64.deb"
