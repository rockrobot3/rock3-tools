#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 铺镜像根目录（与 deb 装机同一份 rr3-pack stage 树，避免第二套装机布局）。
#
# 用法：stage-image.sh <stage-out> <arch> [version]
#   stage-image.sh /tmp/rr3-img amd64 <version>（缺省读仓根 VERSION）
#
# 前置：调用方已在**目标平台**构建好 release 产物（rrd / 六模块 / rr3-ctl /
# rr3-ota-ctl）；交叉腿把 CARGO_TARGET_DIR 指到 `<triple>` 目录，并用
# RR3_PACK_BIN 指向宿主原生 rr3-pack（打包器必须能在当前宿主执行）。
# 本脚本不编译、不下载，只做 载荷组装 → rr3-pack --stage-only →
# 把 `*.stage` 树移到 <stage-out>，供 Containerfile 以该目录为构建上下文。
#
# 发布面仍坚持原生：amd64 用 ubuntu-latest、arm64 用 ubuntu-24.04-arm，两边走
# 同一个 rr3-pack，装机布局只有一份真值；riscv64 的**构建门**（platforms 的
# riscv-image 腿）在 x86 宿主交叉构建后用 QEMU 真跑镜像，仅为提前验证镜像路径，
# 不冒充原生发布腿。
set -euo pipefail
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；stage ${out:-未定}）" >&2' ERR
# 自检（S49-441）：stage-out 形制门在产物检查前，无产物也可跑。
st_expect() { # <标签> <期望码> <关键词> -- <参数...>
  local label="$1" want="$2" needle="$3" rc=0 out self
  shift 3
  [ "${1:-}" = "--" ] && shift
  self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
  if out=$(bash "$self" "$@" 2>&1); then rc=0; else rc=$?; fi
  if [ "$rc" -ne "$want" ] || ! grep -qF -- "$needle" <<<"$out"; then
    printf 'FAIL  stage-image self-test/%s（rc=%s 期望 %s，关键词 %s）\n' "$label" "$rc" "$want" "$needle" >&2
    return 1
  fi
  printf 'PASS  stage-image self-test/%s（rc=%s）\n' "$label" "$rc"
}
# 产物树换位（S49-482）：先拷到同盘临时名，成功后再删旧树换位——拷贝失败旧树原样，
# 不留半成品目录（旧实现先 rm 后 cp，失败即旧树丢失且留半成品）。
rr3_out_put() {
  local tmp="${2}.new.$$"
  rm -rf "$tmp"
  if ! cp -a "$1" "$tmp"; then
    rm -rf "$tmp"
    return 1
  fi
  rm -rf "$2"
  mv -T "$tmp" "$2"
}
self_test() {
  local td link
  td=$(mktemp -d "${TMPDIR:-/tmp}/rr3-stage-st.XXXXXX") || return 1
  trap 'rm -rf "${td:-}"' EXIT
  link="$td/link"
  ln -s "$td" "$link"
  st_expect '符号链接拒' 1 '符号链接' -- "$link/" amd64 || return 1
  st_expect '.. 段拒' 1 '.. 路径段' -- "$td/a/../b" amd64 || return 1
  st_expect '版本号非 X.Y.Z 拒' 1 '不是 X.Y.Z' -- "$td/out" amd64 1.2 || return 1
  st_expect '手误选项拒' 2 '未知参数: --arch' -- --arch amd64 "$td/out" || return 1
  st_expect '多余位置参数拒' 2 '位置参数过多' -- "$td/out" amd64 0.0.8 extra || return 1
  mkdir -p "$td/old" "$td/stage"
  printf 'old\n' >"$td/old/keep"
  if rr3_out_put "$td/nosuch" "$td/old" 2>/dev/null || [ ! -f "$td/old/keep" ]; then
    echo "FAIL  stage-image self-test/换位失败旧树被清空" >&2
    return 1
  fi
  rr3_out_put "$td/stage" "$td/old" || return 1
  if [ ! -d "$td/old" ] || [ -e "$td/old/keep" ]; then
    echo "FAIL  stage-image self-test/换位未替换旧树" >&2
    return 1
  fi
  echo "PASS  stage-image 自检 6/6（符号链接/.. 段/版本形制拒；换位失败旧树保留；用法面拒）"
}
if [ "${1:-}" = "--self-test" ]; then
  self_test
  exit $?
fi
# 用法面形制门（S49-514）：本脚本只收位置参数——手误选项（--arch 等）落进 out 会
# 变成名为 "--arch" 的 stage 目录；第 4 个参数静默丢弃；两路都按用法错 rc=2 点名。
if [ "$#" -gt 3 ]; then
  echo "ERROR: 位置参数过多（$# 个；用法: stage-image.sh <stage-out> <arch> [version]）" >&2
  exit 2
fi
for a in "$@"; do
  case "$a" in -*) echo "ERROR: 未知参数: ${a}（用法: stage-image.sh <stage-out> <arch> [version]）" >&2; exit 2 ;; esac
done
# 仓根按脚本自身定位（S49-499）：旧写法用 git rev-parse，cwd 不在仓内即报
# 「不在 git 仓库内」——自检的路径形制例（符号链接/.. 段）也随之误红。
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

out="${1:-}"
arch="${2:-}"
# 版本读法与发布面同源（ci/lib/release-tag.sh 的 rr3_version_value）：
# 缺省读仓根 VERSION，格式不是 X.Y.Z 即点名退出——不在每个脚本各写一套正则。
# shellcheck source=../ci/lib/release-tag.sh
. ci/lib/release-tag.sh
ver="${3:-$(rr3_version_value)}"
ver="$(rr3_version_check "$ver")" || exit 1
if [ -z "$out" ] || [ -z "$arch" ]; then
  echo "用法: $0 <stage-out> <arch> [version]" >&2
  exit 2
fi
out_clean="$out"
while [ "${out_clean%/}" != "$out_clean" ]; do out_clean="${out_clean%/}"; done
case "$out_clean" in
  ""|.|..)
    echo "ERROR: stage-out 不得为 /、. 或 ..（收到 ${out}）" >&2
    exit 1
    ;;
esac
case "/$out_clean/" in
  */../*)
    echo "ERROR: stage-out 不得含 .. 路径段（收到 ${out}）" >&2
    exit 1
    ;;
esac
# 符号链接门（S49-441）：`rm -rf "$out"` 在 out 带尾随 / 时会穿透符号链接清空链接
# 目标（GNU rm 行为）——危险路径防护必须拒符号链接；统一用去尾斜杠的规范路径。
if [ -L "$out_clean" ]; then
  echo "ERROR: stage-out 是符号链接（拒清空/覆盖）：${out}" >&2
  exit 1
fi
out="$out_clean"

rel="${CARGO_TARGET_DIR:-/tmp/rr3-build}/release"
pack_bin="${RR3_PACK_BIN:-$rel/rr3-pack}"
for b in rrd rr3-ctl rr3-ota-ctl; do
  [ -x "$rel/$b" ] || { echo "缺产物 $rel/${b}（先原生 cargo build --release）" >&2; exit 1; }
done
[ -x "$pack_bin" ] || {
  echo "缺打包器 ${pack_bin}（交叉腿用 RR3_PACK_BIN 指向宿主原生 rr3-pack）" >&2
  exit 1
}
# 镜像模块清单显式（发布策略）：镜像包含哪些模块是发版决策，由
# workflow_release.PUBLISH_MODULES 钉住；与 pack-bundle / pack-arm64 的
# "仓内真值派生"分工不同，勿混。
for m in act brain connect interact sense power; do
  [ -x "$rel/rr3-$m" ] || { echo "缺产物 $rel/rr3-${m}（先原生 cargo build --release）" >&2; exit 1; }
done

pay="$(mktemp -d)"
trap 'rm -rf "${pay:-}" "${pkgdir:-}"' EXIT
mkdir -p "$pay/rr3-modules"
cp "$rel/rrd" "$rel/rr3-ctl" "$rel/rr3-ota-ctl" "$pay/"
for m in act brain connect interact sense power; do
  mkdir -p "$pay/rr3-modules/rr3-$m"
  cp "$rel/rr3-$m" "$pay/rr3-modules/rr3-$m/bin"
  cp "rock3-modules/rr3-$m/module.toml" "$pay/rr3-modules/rr3-$m/manifest.toml"
done

pkgdir="$(mktemp -d)"
pkg="$pkgdir/rr3.deb"
export RR3_DEB_VERSION="$ver"
"$pack_bin" --payload "$pay" --repo "$root" --arch "$arch" \
  --out "$pkg" --stage-only

stage="$pkg.stage"
[ -d "$stage" ] || { echo "rr3-pack 未产出 stage 树: $stage" >&2; exit 1; }
rr3_out_put "$stage" "$out" \
  || { echo "ERROR: stage 树换位失败（旧树保留）：${out}" >&2; exit 1; }
rm -rf "$stage" "$pkgdir"
echo "PASS  镜像根就位: ${out}（arch=${arch}，version=${ver}）"
