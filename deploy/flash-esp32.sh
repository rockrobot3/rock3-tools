#!/usr/bin/env bash
# legacy-map: 新入口见 rock3-contracts/deploy/legacy-flash-map.toml（rr3-flash）
# SPDX-License-Identifier: Apache-2.0
# flash-esp32 —— 微型形态（ESP32）烧录封装脚本（0.0.5 增补轮六 批N9 件二，敞口 13
# 烧录封装半边收口；另三件镜像装配/OTA/回滚仍敞）。
#
# 为什么需要它：esp32-periph-base 的手工档 runner（.cargo/config.toml，`cargo +esp
# run` = 烧录 + monitor）没有版本钉与产物校验。espflash 4.x 构镜像时硬校验 ELF 内
# ESP-IDF app descriptor（缺它镜像被拒，esp32-uart-echo 批C④ 现场补丁 6d3a1ee 先证），
# 而 descriptor 的段尺寸随构建路径漂移——坏镜像应在烧录前拦下，不送上板。
#
# 与 6d3a1ee 先例不同源，尺寸不互借：那边是 esp-hal 裸金属手挂 EspAppDesc
# （.flash.appdesc 0x100 字节）；本工程走 espidf std 路径，descriptor 由 IDF v5.2.2
# 构建自带（.flash.appdesc 0x120 字节，2026-10-22 实测）。两路径各随其版本钉死。
#
# 用法: flash-esp32.sh [--release] [--monitor] [--port <dev>] [--check-only] [--features <list>]
#   --release     release 构建（缺省 debug）
#   --monitor     烧录后进 monitor（退出键 Ctrl+]）
#   --port <dev>  串口设备（缺省 espflash 自动探测）
#   --check-only  干跑：构建 + descriptor 校验后即止，不触串口（无板机器的验证面）
#   --features    额外的 Cargo feature 列表（叠加在装配单推导的计划档上；
#                 classic safe 无 spool，云全链档 tts/cloud 仅 S3 支持，N-33）
#
# 前置门（产线脚本语义：缺件 FAIL 点名，非 CI 门 SKIP 口径）：espflash 4.x（实测
# 4.6.0）、esp 工具链含 rust-src（esp-1.90.0.0）、ldproxy、esp-clang、ESP-IDF v5.2.2
# 本地克隆（版本钉死登记表见 rock3-tools/firmware/espidf-std-hello/README.md）。IDF_PATH 必须由本
# 脚本显式导出：esp-idf-sys 在 IDF_PATH 缺位时回落 managed 仓库（v5.2.1 且会联网探查），
# 与工具链钉版本不一致时构建即失败——门脚本同款导出口径。
set -euo pipefail

cd "$(dirname "$0")/../.." # 仓根
# 产物定位共享单点：target-dir 由仓根 .cargo/config.toml 移出源码区，不得写死
# crate 内 target/（否则编译成功也会被判"ELF 不在树"）。
. ci/lib/cargo-artifact.sh
. ci/lib/esp-plan.sh

PROJ=rock3-tools/firmware/esp32-periph-base
ELF_NAME=esp32-periph-base
PLAN_FEAT="$(rr3_fw_features esp32)"
PARTITIONS="$(rr3_fw_part esp32)"
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；固件 ${ELF_NAME}；串口 ${PORT:-自动}）" >&2' ERR
BUILD=debug
MONITOR=0
PORT=
CHECK_ONLY=0
FEATURES=

while [ $# -gt 0 ]; do
  case "$1" in
    --release) BUILD=release; shift ;;
    --monitor) MONITOR=1; shift ;;
    --port)
      [ $# -ge 2 ] || { echo "FAIL  --port 需要设备路径参数" >&2; exit 2; }
      PORT="$2"; shift 2 ;;
    --check-only) CHECK_ONLY=1; shift ;;
    --features)
      [ $# -ge 2 ] || { echo "FAIL  --features 需要 feature 列表参数" >&2; exit 2; }
      FEATURES="$2"; shift 2 ;;
    *) echo "FAIL  未知参数: ${1}（用法见脚本头注释）" >&2; exit 2 ;;
  esac
done

die() { echo "FAIL  $1" >&2; exit 1; }

export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TERM_COLOR=never

echo "== ① 工具链门（espflash 4.x + esp 工具链/rust-src + ldproxy + esp-clang + IDF v5.2.2）=="
espflash_ver="$(espflash --version 2>/dev/null)" || die "espflash 未安装（cargo install espflash --locked）"
# ${…} 截断必加：bash 3.2（macOS 默认）C locale 下把全角字符首字节并入变量名，
# 裸写法 `$espflash_ver` 紧跟全角括号即 unbound variable——本脚本三处同坑（2026-10-22 实测）
if ! printf '%s\n' "$espflash_ver" | grep -qE '^espflash 4\.'; then
  die "espflash 非 4.x: ${espflash_ver}（版本钉 4.x，实测 4.6.0）"
fi
rustup toolchain list 2>/dev/null | grep -q '^esp' || die "esp 工具链未安装（rustup toolchain install esp）"
esp_sysroot="$(rustc +esp --print sysroot 2>/dev/null)" || die "rustc +esp 不可用"
[ -d "$esp_sysroot/lib/rustlib/src/rust" ] || die "esp 工具链缺 rust-src（build-std 依赖）"
command -v ldproxy >/dev/null 2>&1 || die "ldproxy 未安装（cargo install ldproxy）"
rr3_esp_clang_lib >/dev/null || die "esp-clang 缺位（~/.espup/esp-clang 无 libclang.dylib/.so，bindgen 需 Xtensa 后端）"
[ -f "$HOME/.espressif/frameworks/esp-idf-v5.2.2/tools/idf.py" ] \
  || die "ESP-IDF v5.2.2 本地克隆缺位（~/.espressif/frameworks，见 rock3-tools/firmware/espidf-std-hello/README.md 登记表）"
export IDF_PATH="$HOME/.espressif/frameworks/esp-idf-v5.2.2"
echo "PASS  $espflash_ver + esp 工具链（rust-src 在位）+ ldproxy + esp-clang + IDF v5.2.2"

echo "== ② 构建（cargo +esp build，${BUILD}；镜像注入同 espidf-sentinel-check.sh ⑤）=="
# 管理令牌门（httpd.rs 编译期断言）：烧录产物会被当场使用，缺省公开令牌不得
# 静默进板。生产强令牌与"显式 dev 固件"二选一，未配置即拒烧（fail-closed）。
if [ -z "${RR3_BOARD_ADMIN_TOKEN:-}" ] && [ -z "${RR3_ALLOW_DEV_ADMIN_TOKEN:-}" ]; then
  die "缺管理令牌：生产烧录请 export RR3_BOARD_ADMIN_TOKEN=<强随机值>；仅开发板可 export RR3_ALLOW_DEV_ADMIN_TOKEN=1（公开缺省令牌）"
fi
build_args=(
  --config 'source.crates-io.replace-with="rsproxy-sparse"'
  --config 'source.rsproxy-sparse.registry="sparse+https://rsproxy.cn/index/"'
)
if [ "$BUILD" = release ]; then build_args+=(--release); fi
BUILD_FEAT="$PLAN_FEAT"
if [ -n "$FEATURES" ]; then
  case ",${FEATURES}," in
    *,tts,*|*,cloud,*) die "classic safe 4MB 布局无 spool，云全链仅 S3 支持（N-33）" ;;
  esac
  BUILD_FEAT="${PLAN_FEAT},${FEATURES}"
fi
build_args+=(--no-default-features --features "$BUILD_FEAT")
# 必须在工程目录跑：cargo 只从 cwd 向上找 .cargo/config.toml，工程 target/build-std/
# [env] 配置在 $PROJ/.cargo/ 下，--manifest-path 不改变 config 搜索路径
if ! ( cd "$PROJ" && cargo +esp build "${build_args[@]}" ); then
  die "xtensa-esp32-espidf 构建（${BUILD}）失败"
fi

echo "== ③ 产物在树断言 =="
ELF="$( cd "$PROJ" && rr3_cargo_artifact xtensa-esp32-espidf "$BUILD" "$ELF_NAME" )" \
  || die "无法解析 cargo target_directory（metadata 不可用）"
[ -f "$ELF" ] || die "ELF 不在树: $ELF"
echo "PASS  ELF 在树: $ELF"

# 分区表必须钉到工程真值（N-33：classic 4MB 表 = factory，无 spool；由
# 装配单经 rr3-codegen 生成）：espflash 按 cwd 猜表会落回内置缺省。
[ -f "$PARTITIONS" ] || die "分区表缺位: $PARTITIONS"
grep -Eq '^[[:space:]]*factory,' "$PARTITIONS" || die "分区表无 factory 条目: $PARTITIONS"
if grep -Eq '^[[:space:]]*spool,' "$PARTITIONS"; then
  die "classic 分区表含 spool（N-33 classic safe 无云承载）: $PARTITIONS"
fi
echo "PASS  分区表: ${PARTITIONS}（classic safe 无 spool）"

echo "== ④ descriptor 校验（.flash.appdesc 三查）=="
# 工具链根随装机布局而异：crate 本地 `.embuild`（esp-idf-sys 按 workspace 根推导；
# 外部显式注入 EMBUILD_ROOT 时优先）或 ESP-IDF 全局工具目录
# （ESP_IDF_TOOLS_INSTALL_DIR=global）。两处都查，找不到显式 die——原实现只看
# crate 内 .embuild，路径迁移后 find 非零被 set -e 静默吞掉，干跑门变成"看起来
# 过了"的假绿。
objdump_bin="$(find \
  "${EMBUILD_ROOT:-$PROJ/.embuild}/espressif/tools" \
  "$HOME/.espressif/tools" \
  -name 'xtensa-esp32-elf-objdump' -type f 2>/dev/null | head -1 || true)"
[ -n "$objdump_bin" ] || die "xtensa-esp32-elf-objdump 未找到（查 EMBUILD_ROOT 与 ~/.espressif/tools；IDF 工具链未装？）"
# 查一：节在册（espidf std 构建应自带；esp-hal 裸金属缺它即 6d3a1ee 同款症状）
"$objdump_bin" -h "$ELF" | grep -q '\.flash\.appdesc' || die "ELF 无 .flash.appdesc 节"
# 查二：节尺寸＝IDF v5.2.2 自带 0x120（objdump -h size 列；升级 IDF 需重验整链）
appdesc_size="$("$objdump_bin" -h "$ELF" | awk '$2==".flash.appdesc"{print $3}')"
[ "$appdesc_size" = "00000120" ] \
  || die ".flash.appdesc 尺寸 $appdesc_size ≠ 00000120（IDF v5.2.2 自带尺寸钉）"
# 查三：magic 0xABCD5432（节首四字节，文件内小端 32 54 cd ab）
"$objdump_bin" -s -j .flash.appdesc "$ELF" | grep -q 3254cdab \
  || die ".flash.appdesc 首四字节非 magic 0xABCD5432"
echo "PASS  .flash.appdesc 节在册（0x120 字节）+ magic 0xABCD5432"

if [ "$CHECK_ONLY" = 1 ]; then
  echo "== ⑤ 干跑止步（--check-only）：构建 + 校验已过，未触串口 =="
  exit 0
fi

echo "== ⑤ 烧录（espflash flash$([ "$MONITOR" = 1 ] && echo ' + monitor，退出键 Ctrl+]')）=="
flash_args=(--chip esp32 --partition-table "$PARTITIONS")
if [ -n "$PORT" ]; then flash_args+=(--port "$PORT"); fi
if [ "$MONITOR" = 1 ]; then flash_args+=(--monitor); fi
# 哨兵展开必加：bash 3.2（macOS 默认）+ set -u 下空数组 "${arr[@]}" 即 unbound
# variable（无 --port/--monitor 时数组仅含固定两项）——空时不展开任何词
espflash flash ${flash_args[@]+"${flash_args[@]}"} "$ELF" || die "espflash 烧录失败"
echo "PASS  烧录完成: $ELF → 板"
