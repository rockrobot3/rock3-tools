#!/usr/bin/env bash
# legacy-map: 新入口见 rock3-contracts/deploy/legacy-flash-map.toml（rr3-flash）
# SPDX-License-Identifier: Apache-2.0
# image-esp32 —— 生产烧录档装配：ELF → 单文件整片镜像（espflash save-image --merge）。
# 缺省从构建树取 classic ELF 并先过 flash-esp32.sh --check-only；--elf 供流水线
# 复用已构建产物（不重复编译）。装配后自检三点 magic 与整片尺寸，不上产线。
#
# 用法: image-esp32.sh [--release] [--elf <path>] [--chip <esp32|esp32s3>]
#                      [--flash-size <4mb|8mb|16mb>] [--out <path>]
#                      [--bootloader <bin>] [--partitions <csv>]
set -euo pipefail

self_path="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
cd "$(dirname "$0")/../.."
ROOT_P="$(pwd -P)"
. ci/lib/cargo-artifact.sh
. ci/lib/esp-plan.sh

BUILD=debug
ELF=""
OUT=""
BOOT=""
PARTS=""
CHIP=esp32
FLASH=4mb
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；镜像 ${OUT:-未定}；芯片 ${CHIP}）" >&2' ERR

die() { echo "FAIL  $1" >&2; exit 1; }

st_expect() { # <标签> <期望码> <关键词> -- <参数...>
  local label="$1" want="$2" needle="$3" rc=0 out
  shift 3
  [ "${1:-}" = "--" ] && shift
  if out=$(bash "$self_path" "$@" 2>&1); then rc=0; else rc=$?; fi
  if [ "$rc" -ne "$want" ]; then
    printf 'FAIL  image-esp32 self-test/%s（期望 rc=%s 实得 %s）\n' "$label" "$want" "$rc" >&2
    return 1
  fi
  if ! grep -qF -- "$needle" <<<"$out"; then
    printf 'FAIL  image-esp32 self-test/%s（未点名 %s）\n' "$label" "$needle" >&2
    return 1
  fi
  printf 'PASS  image-esp32 self-test/%s（rc=%s）\n' "$label" "$rc"
}

self_test() {
  local td
  td=$(mktemp -d "${TMPDIR:-/tmp}/rr3-img32-st.XXXXXX") || return 1
  ST_TMP="$td"
  trap 'rm -rf "${ST_TMP:-}"' EXIT
  printf 'elf' >"$td/fake.elf"
  st_expect '未知参数' 1 '未知参数' -- --bogus || return 1
  st_expect 'elf 缺值' 1 '--elf 缺路径' -- --elf || return 1
  st_expect 'chip 非法' 1 'chip 只支持' -- --chip rk3566 || return 1
  st_expect 'flash 非法' 1 'flash-size 只支持' -- --flash-size 2mb || return 1
  st_expect 's3 缺 elf' 1 '需配 --elf' -- --chip esp32s3 || return 1
  st_expect 'elf 不存在' 1 'ELF 不在树' -- --elf /tmp/rr3-no-such.elf --chip esp32 || return 1
  st_expect '源码区 out 拒' 1 '不得写入 rock3 源码区' -- --elf "$td/fake.elf" \
    --out "$ROOT_P/rock3-tools/deploy/rr3-forbidden.bin" || return 1
  echo "PASS  image-esp32 自检 7/7（参数缺失/非法值/源码区产物路径均 rc=1 并点名）"
}

if [ "${1:-}" = "--self-test" ]; then
  self_test
  exit $?
fi

while [ $# -gt 0 ]; do
  case "$1" in
    --release) BUILD=release; shift ;;
    --elf) ELF="${2:?--elf 缺路径}"; shift 2 ;;
    --out) OUT="${2:?--out 缺路径}"; shift 2 ;;
    --bootloader) BOOT="${2:?--bootloader 缺路径}"; shift 2 ;;
    --partitions) PARTS="${2:?--partitions 缺路径}"; shift 2 ;;
    --chip) CHIP="${2:?--chip 缺值}"; shift 2 ;;
    --flash-size) FLASH="${2:?--flash-size 缺值}"; shift 2 ;;
    *) die "未知参数: ${1}（用法见脚本头注释）" ;;
  esac
done

case "$CHIP" in
  esp32) BOOT_OFF=4096 ;;
  esp32s3) BOOT_OFF=0 ;;
  *) die "chip 只支持 esp32 / esp32s3: ${CHIP}" ;;
esac
[ -n "$PARTS" ] || PARTS="$(rr3_fw_part "$CHIP")"

# 分区表按芯片形态校验（N-33）：classic safe = factory 且无 spool；S3 = factory +
# ota_0 + ota_1 + spool（OTA 双槽与存储承载缺一即拒装配）。
rr3_img_parts_ok() { # <chip> <csv>
  local chip="$1" csv="$2" need
  [ -f "$csv" ] || die "分区表缺位: $csv"
  if [ "$chip" = esp32 ]; then
    grep -Eq '^[[:space:]]*factory,' "$csv" || die "classic 分区表无 factory 条目: $csv"
    if grep -Eq '^[[:space:]]*spool,' "$csv"; then
      die "classic 分区表含 spool（N-33 classic safe 无云承载）: $csv"
    fi
    return 0
  fi
  for need in factory ota_0 ota_1 spool; do
    grep -Eq "^[[:space:]]*${need}," "$csv" || die "S3 分区表无 ${need} 条目: $csv"
  done
}

case "$FLASH" in
  4mb) FLASH_BYTES=4194304 ;;
  8mb) FLASH_BYTES=8388608 ;;
  16mb) FLASH_BYTES=16777216 ;;
  *) die "flash-size 只支持 4mb / 8mb / 16mb: ${FLASH}" ;;
esac

if [ -z "$ELF" ]; then
  # flash-esp32.sh 只构建 classic esp32（target/features 固定）；--chip esp32s3 走自动构建面
  # 会拿 esp32 ELF 去装 S3 镜像——必须显式给 --elf。
  [ "$CHIP" = esp32 ] || die "--chip ${CHIP} 需配 --elf（自动构建面只产 classic esp32）"
  echo "== ① 验证面（flash-esp32.sh --check-only）=="
  verif_args=()
  if [ "$BUILD" = release ]; then verif_args+=(--release); fi
  bash rock3-tools/deploy/flash-esp32.sh --check-only ${verif_args[@]+"${verif_args[@]}"} \
    || die "验证面未过（flash-esp32.sh --check-only）"
  ELF="$( cd rock3-tools/firmware/esp32-periph-base \
    && rr3_cargo_artifact xtensa-esp32-espidf "$BUILD" esp32-periph-base )" \
    || die "无法解析 cargo target_directory（metadata 不可用）"
  [ -n "$OUT" ] || OUT="$(dirname "$ELF")/esp32-periph-base-merged.bin"
else
  echo "== ① 复用已构建 ELF（跳过构建）: ${ELF} =="
  [ -f "$ELF" ] || die "ELF 不在树: ${ELF}"
  [ -n "$OUT" ] || OUT="$(dirname "$ELF")/$(basename "${ELF%.elf}")-merged.bin"
fi
[ -f "$ELF" ] || die "ELF 不在树: ${ELF}"
# 产物路径形制门（S49-493）：先解链再判源码区前缀（规范 8a：仓内禁止产品构建产物）。
OUT="$(python3 -c 'import os,sys;print(os.path.realpath(sys.argv[1]))' "$OUT")"
case "$OUT" in
  "$ROOT_P" | "$ROOT_P"/*) die "产物路径不得写入 rock3 源码区: $OUT" ;;
esac
mkdir -p "$(dirname "$OUT")"

echo "== ② 工具链门（espflash 4.x）=="
espflash_ver="$(espflash --version 2>/dev/null)" || die "espflash 未安装（cargo install espflash --locked）"
printf '%s\n' "$espflash_ver" | grep -qE '^espflash 4\.' \
  || die "espflash 非 4.x: ${espflash_ver}（版本钉 4.x）"
command -v xxd >/dev/null 2>&1 || die "xxd 未安装（第 ④ 步三点 magic 自检依赖）"

echo "== ③ 装配面（save-image --merge）=="
# 分区表缺省按芯片取 fw_plan 生成物（N-33）：espflash 猜不到即用内置缺省。
rr3_img_parts_ok "$CHIP" "$PARTS"
merge_args=(--chip "$CHIP" --merge --flash-size "$FLASH" --partition-table "$PARTS")
[ -n "$BOOT" ] && merge_args+=(--bootloader "$BOOT")
espflash save-image ${merge_args[@]+"${merge_args[@]}"} "$ELF" "$OUT" \
  || die "save-image 装配失败"

echo "== ④ 自校验面（三点 magic + 整片尺寸）=="
# 引导镜像@BOOT_OFF 首字节 0xE9（classic 0x1000 / S3 0x0，按芯片别）
boot_magic="$(xxd -p -s "$BOOT_OFF" -l 1 "$OUT")"
[ "$boot_magic" = "e9" ] || die "bootloader@${BOOT_OFF} 首字节 ${boot_magic} ≠ e9"
# 分区表@0x8000 头两字节 AA50（ESP-IDF 分区表条目 magic，两类芯片同位）
pt_magic="$(xxd -p -s 32768 -l 2 "$OUT")"
[ "$pt_magic" = "aa50" ] || die "分区表@0x8000 头两字节 ${pt_magic} ≠ aa50"
# app@0x10000 首字节 0xE9（factory 槽 app image magic）
app_magic="$(xxd -p -s 65536 -l 1 "$OUT")"
[ "$app_magic" = "e9" ] || die "app@0x10000 首字节 ${app_magic} ≠ e9"
img_bytes="$(wc -c < "$OUT" | tr -d ' ')"
[ "$img_bytes" = "$FLASH_BYTES" ] \
  || die "镜像尺寸 ${img_bytes} ≠ ${FLASH_BYTES}（${FLASH} 整片；merge padding 漂移即红）"
echo "PASS  三点 magic（${BOOT_OFF}=e9 / 0x8000=aa50 / 0x10000=e9）+ 整片 ${FLASH_BYTES} B"
echo "== ⑤ 产线交付物就绪: ${OUT}（整片直烧 0x0，不触串口）=="
