#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Pi 4B 工厂整盘镜像构建（S45 / P-13）：锁定基础镜像 digest -> 解压 -> 供给分区
# 注入与回读 -> xz 压缩 -> 签名清单。基础镜像不入仓、不挂载 loop、不越权写设备。
#
# 用法:
#   image-pi4b.sh --base <pi-os-lite.img|.img.xz> --base-digest sha256:<hex> \
#     --provision <rr3-provision.toml> --out <rockrobot3-pi4b.img.xz> \
#     --sign-key <seed.hex> [--rr3-flash <bin>] \
#     [--partition-table <file>] [--version <X.Y.Z>] [--commit <sha>]
#
# 契约: rock3-contracts/deploy/pi4b-image.toml（base_digest_required=true、
# provision_file=/boot/firmware/rr3-provision.toml、artifact 名与首启五字段）。
# 退出码: 0 ok / 2 用法 / 3 输入或 digest / 4 注入回读 / 5 压缩或清单。
set -euo pipefail
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}）" >&2' ERR

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
base="" digest="" prov="" out="" key="" flash="" ptab="" ver="" commit="" built_at=""
usage() { sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit "${1:-2}"; }
die() { printf 'FAIL  %s\n' "$1" >&2; exit "${2:-3}"; }

# 帮助退出码自检（S49-526）：--help 是主动求帮助，须 rc=0 打用法（旧写法 usage 硬编码
# exit 2，与用法错同码）；缺值/误参仍 rc=2 并点名（pi-image-smoke 负例锁死消息）。
if [ "${1:-}" = "--self-test" ]; then
  rc=0; out=$(bash "$0" --help 2>&1) || rc=$?
  [ "$rc" -eq 0 ] && grep -qF '用法:' <<<"$out" || { echo "FAIL  image-pi4b self-test/--help 未 rc=0 打用法（rc=${rc}）" >&2; exit 1; }
  ! grep -qF 'set -euo' <<<"$out" || { echo "FAIL  image-pi4b self-test/--help 泄出脚本实现行（sed 行段越界）" >&2; exit 1; }
  rc=0; out=$(bash "$0" --base 2>&1) || rc=$?
  [ "$rc" -eq 2 ] && grep -qF '参数 --base 缺值' <<<"$out" || { echo "FAIL  image-pi4b self-test/缺值未按用法错拒（rc=${rc}）" >&2; exit 1; }
  echo "PASS  image-pi4b 自检（--help rc=0 打用法；缺值 rc=2 点名）"; exit 0
fi

while [ $# -gt 0 ]; do
  case "$1" in
  --base | --base-digest | --provision | --out | --sign-key | --rr3-flash | --partition-table | --version | --commit | --built-at)
    [ "$#" -ge 2 ] || die "参数 $1 缺值（--help 查看用法）" 2
    ;;
  esac
  case "$1" in
  --base) base="${2:-}"; shift 2 ;;
  --base-digest) digest="${2:-}"; shift 2 ;;
  --provision) prov="${2:-}"; shift 2 ;;
  --out) out="${2:-}"; shift 2 ;;
  --sign-key) key="${2:-}"; shift 2 ;;
  --rr3-flash) flash="${2:-}"; shift 2 ;;
  --partition-table) ptab="${2:-}"; shift 2 ;;
  --version) ver="${2:-}"; shift 2 ;;
  --commit) commit="${2:-}"; shift 2 ;;
  --built-at) built_at="${2:-}"; shift 2 ;;
  -h | --help) usage 0 ;;
  *) die "未知参数: $1（--help 查看用法）" 2 ;;
  esac
done

[ -n "$base" ] && [ -n "$digest" ] && [ -n "$prov" ] && [ -n "$out" ] && [ -n "$key" ] ||
  die "缺必填参数（--base/--base-digest/--provision/--out/--sign-key）" 2
[ -f "$base" ] || die "基础镜像不存在: $base"
[ -f "$prov" ] || die "供给文件不存在: $prov"
[ -f "$key" ] || die "签名种子不存在: $key"
if [ -n "$ptab" ]; then
  [ -f "$ptab" ] || die "分区表不存在: $ptab"
  ptab="$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$ptab")"
fi

case "$digest" in
sha256:*) want="${digest#sha256:}" ;;
*) die "--base-digest 形制须为 sha256:<64hex>" 3 ;;
esac
[ "${#want}" -eq 64 ] || die "--base-digest 长度须为 64 hex" 3
case "$want" in *[!0-9a-f]*) die "--base-digest 形制须为 sha256:<64hex>（含非 hex 字符）" 3 ;; esac

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}
got="$(sha256_of "$base")"
[ "$got" = "$want" ] || die "基础镜像 digest 不符（期望 ${want}，实际 ${got}）——拒绝构建" 3
echo "PASS  基础镜像 digest 锁定: sha256:$got"

# 输出/清单不得落进 rock3 源码区（规范 8a：仓内禁止产品构建产物）；realpath
# 先解开符号链接，堵「符号链接父目录绕过前缀门写进源码区」（S49-433）。
out="$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$out")"
case "$out" in
"$root" | "$root"/*) die "--out 不得写入 rock3 源码区: $out" 3 ;;
esac
mkdir -p "$(dirname "$out")"
key="$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$key")"

if [ -z "$flash" ]; then
  if [ -n "${RR3_FLASH:-}" ]; then
    flash="$RR3_FLASH"
  elif command -v rr3-flash >/dev/null 2>&1; then
    flash="$(command -v rr3-flash)"
  else
    flash="${CARGO_TARGET_DIR:-/tmp/rr3-build}/release/rr3-flash"
  fi
fi
[ -x "$flash" ] || die "缺 rr3-flash 可执行文件（用 --rr3-flash 或 RR3_FLASH 指定；先在仓外构建）" 3
flash="$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$flash")"

tmp="$(mktemp -d "${TMPDIR:-/tmp}/rr3-pi-img.XXXXXX")"
trap 'rm -rf "${tmp:-}"' EXIT
raw="$tmp/base.img"
case "$base" in
*.xz) xz -dc "$base" >"$raw" ;;
*) cp "$base" "$raw" ;;
esac
echo "PASS  基础镜像展开: $(stat -c %s "$raw" 2>/dev/null || wc -c <"$raw") bytes"

"$flash" provision-image --target pi4b --image "$raw" --from "$prov" --json >"$tmp/inject.json" ||
  die "provision-image 注入失败（见上）" 4
python3 - "$tmp/inject.json" <<'PY'
import json, sys
v = json.load(open(sys.argv[1], encoding="utf-8"))
if v.get("partition_injected") is not True or v.get("readback") is not True:
    raise SystemExit(f"FAIL  注入回执未确认：{v}")
if v.get("fs") not in ("vfat", "vfat-mbr", "ext4"):
    raise SystemExit(f"FAIL  未知分区类型：{v.get('fs')}")
print(f"PASS  供给分区注入并回读: fs={v['fs']} path={v.get('partition_path')} bytes={v.get('bytes')}")
PY

case "$out" in
*.xz) xz -T1 -6 -c "$raw" >"$out" ;;
*) cp "$raw" "$out" ;;
esac
[ -s "$out" ] || die "输出镜像为空: $out" 5
out_sha="$(sha256_of "$out")"
out_size="$(stat -c %s "$out" 2>/dev/null || wc -c <"$out")"
echo "PASS  工厂镜像写出: $out sha256=$out_sha bytes=$out_size"

ver="${ver:-$(cat "$root/VERSION" 2>/dev/null || echo 0.0.0)}"
commit="${commit:-$(git -C "$root" rev-parse --short=12 HEAD 2>/dev/null || echo unknown)}"
built_at="${built_at:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}"
ptab_args=()
[ -z "$ptab" ] || ptab_args=(--partition-table "$ptab")
(cd "$(dirname "$out")" && python3 "$root/rock3-tools/deploy/image-manifest-gen.py" \
  --target pi4b --version "$ver" --commit "$commit" --built-at "$built_at" \
  --key-file "$key" --out . \
  --artifact "$(basename "$out"):merged:$(basename "$out")" \
  ${ptab_args[@]+"${ptab_args[@]}"} \
  --boot-marker "Linux version" --negative-marker "Kernel panic" \
  --verify-bin "$flash" >/dev/null) || die "签名清单生成失败（rc=$?；见上）" 5
mp="$(dirname "$out")/image-manifest-pi4b.toml"
[ -f "$mp" ] || die "清单未生成: $mp" 5
echo "PASS  签名清单: $mp"
echo "PASS  Pi 4B 工厂镜像完成: provision=$(basename "$prov") manifest=$(basename "$mp")"
