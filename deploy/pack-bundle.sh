#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 版本化部署包（A10）：把同一 commit 的二进制、装配单、契约、模块清单/配置打成
# 一个单元，杜绝"只换 rrd 不换 profile/模块"的版本偏斜（2026-11-08 真板实录：
# HEAD rrd + 旧 profile/旧模块 → 装载拒启 + 描述符键不认 → 模块崩溃循环）。
#
# 用法：bash rock3-tools/deploy/pack-bundle.sh [target-triple] [out.tar.gz]
# 前置：先跑 bash ci/platform/cross-artifacts.sh <triple> <arch> <assert>（产物在 /tmp/rr3-build）。
# 产物：<out>.tar.gz，内含 rockrobot3-<commit>/{bin,modules,profiles,contracts,
#       hardware,BUNDLE_VERSION}；BUNDLE_VERSION 记录 commit/target/构建时间。
#
# 音频件例外（R13）：ALSA 与 musl 全静态结构性互斥，交叉件在宿主档必落 placeholder
# ——rr3-interact 播放面探活会 exit(1)（2026-11-09 真板实录）。设
# `RR3_BUNDLE_NATIVE_DIR=<dir>` 可把板上原生构建件覆盖进包：目录形状接受
# `<dir>/<模块名>/<模块名>` 或 `<dir>/<模块名>/bin`（后者即 build-onboard 的
# payload 布局）。覆盖件写入 BUNDLE_VERSION 的 natives 行，装机后仍可追溯。
set -euo pipefail

# 用法面形制门（S49-511）：手误选项不得落进 TARGET 报「产物定位失败」（把 --target
# 读成三元组，cargo 报错难归因）；-h/--help 直接给用法，其余 -* 按用法错 rc=2 点名。
for a in "$@"; do
  case "$a" in
    -h | --help) sed -n '7,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "FAIL  未知参数: ${a}（用法: bash pack-bundle.sh [target-triple] [out.tar.gz]）" >&2; exit 2 ;;
  esac
done

ROOT=$(cd "$(dirname "$0")/../.." && pwd -P)
TARGET=${1:-aarch64-unknown-linux-musl}
COMMIT=$(git -C "$ROOT" rev-parse --short=12 HEAD)
OUT=${2:-/tmp/rockrobot3-$COMMIT-$TARGET.tar.gz}
STAGE=$(mktemp -d "${TMPDIR:-/tmp}/rr3-bundle.XXXXXX")
trap 'rm -rf "$STAGE"' EXIT

# 产物定位共享单点（与烧录/镜像门同源）：target-dir 在源码区外，不得写死
. "$ROOT/ci/lib/cargo-artifact.sh"
# 模块清单取仓内真值（rock3-modules/rr3-*/module.toml），不再在脚本里抄名字。
. "$ROOT/ci/lib/runtime-members.sh"

die() { echo "FAIL  $*" >&2; exit 1; }
# 意外退出必须可归因（批295）：`set -e` 下的裸命令失败不经过 die，只剩退出码与
# 空树干——出包链是发布面载荷来源，卡住时必须能看到失败命令与产物路径。
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；产物 ${OUT}）" >&2' ERR

# 产物路径形制门（S49-489）：先解链再判源码区前缀（规范 8a：仓内禁止产品构建产物）；
# 父目录缺位先建，堵 tar 失败只剩 ERR 噪声。
OUT=$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$OUT")
case "$OUT" in
"$ROOT" | "$ROOT"/*) die "产物路径不得写入 rock3 源码区: $OUT" ;;
esac
mkdir -p "$(dirname "$OUT")"

mods=$(rr3_modules "$ROOT") || die "仓内没有任何 rock3-modules/rr3-*/module.toml（模块清单真值缺席）"

B="$STAGE/rockrobot3-$COMMIT"
mkdir -p "$B/bin" "$B/profiles" "$B/contracts" "$B/hardware" "$B/modules"

for name in rrd rr3-ctl; do
  src=$( cd "$ROOT/rock3-base/runtime" && rr3_cargo_artifact "$TARGET" release "$name" ) \
    || die "$name 产物定位失败"
  [ -f "$src" ] || die "$name 未构建: ${src}（先跑 bash ci/platform/cross-artifacts.sh 构建 ${TARGET} 产物）"
  install -m755 "$src" "$B/bin/$name"
done
src=$( cd "$ROOT/rock3-base/ota/rr3-ota-ctl" && rr3_cargo_artifact "$TARGET" release rr3-ota-ctl ) \
  || die "rr3-ota-ctl 产物定位失败"
[ -f "$src" ] || die "rr3-ota-ctl 未构建: ${src}（先跑 bash ci/platform/cross-artifacts.sh 构建 ${TARGET} 产物）"
install -m755 "$src" "$B/bin/rr3-ota-ctl"

NATIVE_DIR=${RR3_BUNDLE_NATIVE_DIR:-}
natives=""
components="rrd,rr3-ctl,rr3-ota-ctl"
for m in $mods; do
  # musl 交叉例外：brain 的 ring 需目标 C 工具链，musl/rust-lld 腿不带；归板上原生
  # 构建（与 cross-artifacts 第四参、pack-arm64 的同一分工）。新模块默认随包。
  if [ "$m" = brain ]; then
    continue
  fi
  name="rr3-$m"
  src=""
  if [ -n "$NATIVE_DIR" ]; then
    for cand in "$NATIVE_DIR/$name/$name" "$NATIVE_DIR/$name/bin"; do
      if [ -x "$cand" ]; then
        src=$cand
        natives="$natives$name,"
        break
      fi
    done
  fi
  if [ -z "$src" ]; then
    src=$( cd "$ROOT/rock3-modules/$name" && rr3_cargo_artifact "$TARGET" release "$name" ) \
      || die "$name 产物定位失败"
    [ -f "$src" ] || die "$name 未构建: ${src}（先跑 bash ci/platform/cross-artifacts.sh 构建 ${TARGET} 产物）"
  fi
  mkdir -p "$B/modules/$name"
  install -m755 "$src" "$B/modules/$name/$name"
  cp "$ROOT/rock3-modules/$name/module.toml" "$B/modules/$name/"
  for cfg in "$ROOT/rock3-modules/$name"/config*.toml; do
    [ -f "$cfg" ] && cp "$cfg" "$B/modules/$name/"
  done
  components="$components,$name"
done

cp -R "$ROOT/rock3-profiles/." "$B/profiles/"
cp -R "$ROOT/rock3-contracts/." "$B/contracts/"
cp -R "$ROOT/rock3-hardware/." "$B/hardware/"
# 三个数据仓在本仓是子模块：.git 是 gitdir 指针文件，不该随发布包落板
find "$B/profiles" "$B/contracts" "$B/hardware" -name .git -prune -exec rm -rf {} +

natives="${natives%,}"
cat > "$B/BUNDLE_VERSION" <<EOF
commit=$COMMIT
built_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
target=$TARGET
components=$components
natives=$natives
EOF

tar -C "$STAGE" -czf "$OUT" "rockrobot3-$COMMIT"

echo "PASS  部署包: $OUT"
echo "      版本: commit=$COMMIT target=$TARGET native=${natives:-无}"
