#!/usr/bin/env bash
# legacy-map: 新入口见 rock3-contracts/deploy/legacy-flash-map.toml（rr3-flash）
# SPDX-License-Identifier: Apache-2.0
# 发布固件集装配（publish firmware job 的产物合同，2026-11-27 批135 从 workflow 收出）：
# 把 classic safe / S3 full 两只 release ELF 与同树 bootloader 装配成对外发布的
# 七件集，并做三道只读判据：
#   ① ELF 与 bootloader 必须在（缺一件即红——发布集缺件比不发更贵）；
#   ② 分区表必须含 spool 条目（CONFIG_PARTITION_TABLE_CUSTOM 未生效时编译照绿，
#      但板上没有 spool，只能靠发布面拦）；
#   ③ bootloader 首字节必须是 e9（不是 ESP 引导镜像即红）。
# 名称与 sha 清单是发布合同的一部分：改名/加件走发布评审，不在这里悄悄改。
#
# 用法：bash rock3-tools/deploy/fw-set.sh --from <classic-elf> <s3-elf> \
#         <classic-bootloader> <s3-bootloader> [--out <目录>]
#   缺省输出到仓根（CI 的 GITHUB_WORKSPACE）；--out 供本地干跑（不污染工作区）。
# 退出码：0 = 七件齐且判据全过；1 = 缺件/判据红；2 = 用法错。
set -euo pipefail
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；输出 ${out:-未定}）" >&2' ERR

# 叶内读取锚本脚本所在叶（批950）：分区表/FLASHING.md 与本脚本同叶，git
# toplevel 随调用目录漂移（伞仓根 vs 叶根）——脚本相对锚两种上下文同解。
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

st_expect() { # <标签> <期望码> <关键词> -- <参数...>
  local label="$1" want="$2" needle="$3" rc=0 out
  shift 3
  [ "${1:-}" = "--" ] && shift
  if out=$(bash "$here/$(basename "$0")" "$@" 2>&1); then rc=0; else rc=$?; fi
  if [ "$rc" -ne "$want" ]; then
    printf 'FAIL  fw-set self-test/%s（期望 rc=%s 实得 %s）\n' "$label" "$want" "$rc" >&2
    return 1
  fi
  if ! grep -qF -- "$needle" <<<"$out"; then
    printf 'FAIL  fw-set self-test/%s（未点名 %s）\n' "$label" "$needle" >&2
    return 1
  fi
  printf 'PASS  fw-set self-test/%s（rc=%s）\n' "$label" "$rc"
}

self_test() {
  local td
  td=$(mktemp -d "${TMPDIR:-/tmp}/rr3-fw-set.XXXXXX") || return 1
  ST_TMP="$td"
  trap 'rm -rf "${ST_TMP:-}"' EXIT
  printf 'classic-elf' >"$td/classic.elf"
  printf 's3-elf' >"$td/s3.elf"
  printf '\xe9' >"$td/good.bin"
  printf '\x00' >"$td/bad.bin"
  st_expect '无参数' 2 '用法:' -- || return 1
  st_expect '未知参数' 2 '用法:' -- --bogus || return 1
  st_expect 'from 缺件' 2 '用法:' -- --from "$td/classic.elf" || return 1
  st_expect 'out 缺值' 2 '用法:' -- --out || return 1
  st_expect '缺 ELF' 1 '发布集缺件' -- --from "$td/nope.elf" "$td/s3.elf" \
    "$td/good.bin" "$td/good.bin" --out "$td/o-missing" || return 1
  st_expect '坏 bootloader' 1 '首字节非 e9' -- --from "$td/classic.elf" "$td/s3.elf" \
    "$td/bad.bin" "$td/good.bin" --out "$td/o-bad" || return 1
  st_expect '正例七件' 0 'rr3-periph-base-esp32s3-full-dev.elf' -- \
    --from "$td/classic.elf" "$td/s3.elf" "$td/good.bin" "$td/good.bin" \
    --out "$td/o-ok" || return 1
  [ -s "$td/o-ok/firmware-sha256.txt" ] || {
    echo 'FAIL  fw-set self-test/正例缺 firmware-sha256.txt' >&2
    return 1
  }
  echo "PASS  fw-set 自检 7/7（用法错 rc=2；缺件/坏 magic rc=1 点名；正例七件齐）"
}

if [ "${1:-}" = "--self-test" ]; then
  self_test
  exit $?
fi

root="$(git rev-parse --show-toplevel 2>/dev/null)" || {
  echo "ERROR: git rev-parse --show-toplevel 失败——请在本仓内执行。" >&2
  exit 1
}
usage() {
  echo "用法: ${0} --from <classic-elf> <s3-elf> <classic-boot> <s3-boot> [--out <目录>]" >&2
  exit 2
}
out="$root"
args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --from) shift; [ $# -ge 4 ] || { echo "ERROR: --from 需要四个路径。" >&2; usage; }
            args=("$1" "$2" "$3" "$4"); shift 4 ;;
    --out)  shift; [ $# -ge 1 ] || { echo "ERROR: --out 缺参数。" >&2; usage; }
            out="$1"; shift ;;
    *)      usage ;;
  esac
done
[ ${#args[@]} -eq 4 ] || usage
mkdir -p "$out"

rr3_fw_copy() {
  local src="$1" dst="$out/$2"
  [ -f "$src" ] || { echo "::error title=fw-elf::发布集缺件: ${src}"; exit 1; }
  cp "$src" "$dst"
}

# ③ bootloader 首字节 e9：不是 ESP 引导镜像就不进发布集。
rr3_fw_magic() {
  local f="$1" b
  b="$(head -c 1 "$f" | od -An -tx1 | tr -d ' \n')"
  if [ "$b" != "e9" ]; then
    echo "::error title=fw-boot::${f##*/} 首字节非 e9（不是 ESP 引导镜像）"
    exit 1
  fi
}

# ② 分区表 spool 条目：发布面必拦（板侧没有 spool = 存储承载缺失）。
rr3_fw_parts() {
  cp "$here/../firmware/esp32-periph-base/partitions.csv" "$out/rr3-partitions.csv"
  if ! grep -Eq '^[[:space:]]*spool' "$out/rr3-partitions.csv"; then
    echo "::error title=fw-partitions::rr3-partitions.csv 缺 spool 条目"
    exit 1
  fi
}

rr3_fw_copy "${args[0]}" rr3-periph-base-esp32-safe-dev.elf
rr3_fw_copy "${args[1]}" rr3-periph-base-esp32s3-full-dev.elf
rr3_fw_copy "${args[2]}" rr3-bootloader-esp32-dev.bin
rr3_fw_copy "${args[3]}" rr3-bootloader-esp32s3-dev.bin
rr3_fw_parts
rr3_fw_magic "$out/rr3-bootloader-esp32-dev.bin"
rr3_fw_magic "$out/rr3-bootloader-esp32s3-dev.bin"
cp "$here/README.md" "$out/FLASHING.md"
test -s "$out/FLASHING.md"
ls -l "$out"/rr3-periph-base-*.elf "$out"/rr3-bootloader-*.bin \
      "$out"/rr3-partitions.csv "$out"/FLASHING.md
(
  cd "$out"
  # sha256 工具：Linux runner 有 sha256sum；macOS 本机干跑用 shasum -a 256。
  if command -v sha256sum >/dev/null 2>&1; then
    sha=(sha256sum)
  else
    sha=(shasum -a 256)
  fi
  "${sha[@]}" rr3-periph-base-esp32-safe-dev.elf \
              rr3-periph-base-esp32s3-full-dev.elf \
              rr3-bootloader-esp32-dev.bin rr3-bootloader-esp32s3-dev.bin \
              rr3-partitions.csv FLASHING.md \
    | tee firmware-sha256.txt
)
