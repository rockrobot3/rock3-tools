#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ESP32-S3 外设底座构建门（W1/T2，批N35 件八）。与 esp32-periph-base-check.sh
# 同款门禁形态：宿主工具链 check 必红（xtensa + build-std + esp-idf-sys），本脚本
# 单独覆盖。SKIP 纪律同款：工具链缺位 = 本地 SKIP / CI 即红（rock3-tools/ci/lib/skip.sh）；在位但编译失败 = FAIL；
# 退出 0 但产物不在树 = FAIL。
#
# 与 classic 门的差异只有三处：MCU=esp32s3、--target xtensa-esp32s3-espidf、ELF 路径；
# 外加芯片档 feature（`--no-default-features --features esp32s3`——esp-idf-sys 的
# rustc-cfg 不跨 crate 传播，本 crate 以 Cargo feature 表达芯片档，见 Cargo.toml）。
# 2026-11-27 批123：前置四查与 clippy 腿已抽 `rock3-tools/ci/lib/esp-env.sh` 公共实现，
# 两门只保留各自的构建腿；S3 门同批补齐此前漏掉的 clippy -D warnings 面。
# 芯片专属 sdkconfig 由 esp-idf-sys 按 MCU 自动叠加 sdkconfig.defaults.esp32s3
# （BUILD-OPTIONS.md：<path>.<mcu> 更具体者覆盖），本脚本不显式传 SDKCONFIG。
#
# 本门只验**构建面**；上板验收（Flash/PSRAM 识别、I2C 0x3C、OLED、双轴、ADC 标定、
# 双麦 DoA、与 classic 的字节/行为对拍）走 W1/T2 runbook，不属 CI。
set -uo pipefail
root="$(git rev-parse --show-toplevel 2>/dev/null)" || {
  echo "ERROR: git rev-parse --show-toplevel 失败——当前目录不在 git 仓库内。" >&2
  exit 1
}
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TERM_COLOR=never
# 管理令牌门（httpd.rs 编译期断言）：本门只验构建面、不产生产镜像，显式允许
# 公开缺省令牌；生产镜像必须带 RR3_BOARD_ADMIN_TOKEN（见 rock3-tools/deploy/flash-esp32.sh）。
export RR3_ALLOW_DEV_ADMIN_TOKEN=1
fail=0

cd "$root/rock3-tools/firmware/esp32-periph-base" || { echo "ERROR: 无法进入 rock3-tools/firmware/esp32-periph-base" >&2; exit 1; }
# 产物定位共享单点：target-dir 由仓根 .cargo/config.toml 移出源码区，不得写死
# crate 内 target/（否则编译成功也会被判"ELF 不在树"）。
. "$root/rock3-tools/ci/lib/cargo-artifact.sh"
. "$root/rock3-tools/ci/lib/cargo-net.sh"
. "$root/rock3-tools/ci/lib/skip.sh"

# W7-b1a 分区表核验时间锚：先于本门任何构建创建（语义同 classic 门）。
part_marker=/tmp/rr3-part-marker-esp32s3
: > "$part_marker"

# 前置（工具链/目标/IDF/esp-clang/镜像/venv/芯片档 MCU）走公共实现：两条 esp 门
# 共用一份，2026-11-27 批123 起不再各写复制体。
. "$root/rock3-tools/ci/lib/esp-env.sh"
rr3_esp_preflight xtensa-esp32s3-espidf "esp32s3-periph-base 门" esp32s3

# ⑧pre clippy 门（2026-11-27 批123 补面）：classic 门自 2026-11-21 起就有 clippy
# -D warnings，S3 门此前只有构建面——同一 crate 的 S3 专属 cfg 分支因此零告警覆盖。
# 以固件最全特性档（esp32s3,autonomy,tts）+ all-targets 跑同一门。
if ! rr3_esp_step clippy rr3_esp_clippy esp32s3-periph-base /tmp/rr3-esp32s3-periph-clippy.log \
     --target xtensa-esp32s3-espidf \
     --no-default-features --features esp32s3,autonomy,tts; then
  fail=1
fi

# target-dir 由仓根 .cargo/config.toml 统一到 /tmp/rr3-build（P0-5）
elf="$(rr3_cargo_artifact xtensa-esp32s3-espidf debug esp32-periph-base)" || {
  echo "FAIL  无法解析 cargo target_directory（metadata 不可用）" >&2
  exit 1
}
if rr3_esp_step debug rr3_esp_cargo --target xtensa-esp32s3-espidf \
     --no-default-features --features esp32s3; then
  if [ -f "$elf" ]; then
    echo "PASS  esp32s3-periph-base xtensa-esp32s3-espidf 构建（W1/T2 构建面）: $elf"
  else
    echo "FAIL  编译退出 0 但 ELF 不在树: $elf" >&2
    fail=1
  fi
else
  echo "FAIL  esp32-periph-base xtensa-esp32s3-espidf 构建失败" >&2
  fail=1
fi

# ⑦b W4-1 I2S TX 验收档编译面（spk-tone feature；默认固件零行为变化）
rr3_esp_step spk-tone rr3_esp_build "S3 spk-tone 档构建（W4-1 I2S TX 验收面）" \
  "S3 spk-tone 档构建失败" --target xtensa-esp32s3-espidf \
  --no-default-features --features esp32s3,spk-tone || fail=1

# ⑦c W3-2a 自治档编译面（autonomy feature：SNTP 对时；默认固件零行为变化）
rr3_esp_step autonomy rr3_esp_build "S3 autonomy 档构建（W3-2a SNTP）" \
  "S3 autonomy 档构建失败" --target xtensa-esp32s3-espidf \
  --no-default-features --features esp32s3,autonomy || fail=1

# ⑦d W4-2 播放面编译（tts feature；与 autonomy 组合＝W6 全链固件形态；
#     与 spk-tone 互斥，故单独一条腿）
rr3_esp_step autonomy+tts rr3_esp_build "S3 autonomy+tts 档构建（W4-2 播放面）" \
  "S3 autonomy+tts 档构建失败" --target xtensa-esp32s3-espidf \
  --no-default-features --features esp32s3,autonomy,tts || fail=1

# ⑦g W7-b1a 分区表落地核验（ADR-0031）：两芯片共用 partitions.csv，S3 腿同样
#     必须看到 spool 条目（跨芯片快速部署是本项目核心口径，不按芯片漂移）。
if rr3_partition_has xtensa-esp32s3-espidf spool "$part_marker" \
     "$root/rock3-tools/firmware/esp32-periph-base/partitions.csv"; then
  echo "PASS  S3 分区表含 spool 条目（W7-b1a 存储承载）"
else
  echo "FAIL  S3 分区表未含 spool（查 sdkconfig.defaults CUSTOM/FILENAME 与 partitions.csv）" >&2
  fail=1
fi

# ⑧ 纯逻辑单测编译面（同 classic 门 ⑧；xtensa 目标本机不可跑，--no-run 只验编译）
s3_test_log=/tmp/rr3-esp32s3-periph-test.log
if ! rr3_esp_step test-spk rr3_esp_test_build \
  "甲面单测编译（--no-run）：S3 目标纯逻辑层单测在编" \
  "esp32-periph-base S3 单测编译失败（cargo +esp test --no-run）" \
  "$s3_test_log" --target xtensa-esp32s3-espidf \
  --no-default-features --features esp32s3,spk-tone,autonomy; then
  fail=1
fi

# ⑧b W4-2b 云 TTS/播放面测试码编译（tts 与 spk-tone 互斥，故单列一条）
s3_tts_test_log=/tmp/rr3-esp32s3-periph-tts-test.log
rr3_esp_step test-tts rr3_esp_test_build \
  "甲面 S3 tts 档单测编译（--no-run）：cloud/playout 测试码在编" \
  "esp32-periph-base S3 tts 单测编译失败" \
  "$s3_tts_test_log" --target xtensa-esp32s3-espidf \
  --no-default-features --features esp32s3,autonomy,tts || fail=1

# ⑨ release 构建面（生产烧录档 = 发布 full 档）：dev 档 opt-level=2 只代表
# 开发构建，release 的 codegen/LTO 差异必须独立出产物证据；feature 集与
# publish firmware job 逐字同参（esp32s3,autonomy,tts），tag 时不再首次编译。
rr3_esp_step release rr3_esp_release xtensa-esp32s3-espidf S3 \
  --no-default-features --features esp32s3,autonomy,tts || fail=1
rel_elf="$RR3_ESP_REL_ELF"
rel_boot="$RR3_ESP_REL_BOOT"

# ⑩ 生产烧录档装配（full 档 = 单文件整片镜像）：产线与无工具链机器只需整片
#    直烧 0x0。espflash 缺位按 SKIP 纪律（CI 预装 4.6.0）。
if [ -f "$rel_elf" ]; then
  merged=/tmp/rr3-build/esp32s3-full-merged.bin
  img_args=(--elf "$rel_elf" --chip esp32s3 --flash-size 16mb --out "$merged"
            --partitions "$root/rock3-tools/firmware/esp32-periph-base/partitions.csv")
  [ -n "${rel_boot:-}" ] && img_args+=(--bootloader "$rel_boot")
  rr3_esp_image S3 "$merged" /tmp/rr3-esp32s3-merge.log \
    "$root/rock3-tools/deploy/image-esp32.sh" ${img_args[@]+"${img_args[@]}"} || fail=1
fi

rr3_esp_time_note s3
exit "$fail"
