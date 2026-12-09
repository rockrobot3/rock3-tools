#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ESP32 外设底座构建门（0.0.5 增补轮五 批B）。check.sh ④/⑥ 显式排除
# rock3-tools/firmware/esp32-periph-base：xtensa-esp32-espidf 目标编译需 esp fork 工具链
# （cargo +esp）+ build-std + esp-idf-sys（ESP-IDF v5.2.2 本地克隆 + ldproxy +
# 乐鑫 LLVM fork esp-clang），宿主工具链 check 必红，本脚本单独覆盖。SKIP 纪律
# 同 espidf-sentinel-check.sh：工具链缺位 = 本地 SKIP / CI 即红（rock3-tools/ci/lib/skip.sh）；工具链在位但
# 编译失败 = FAIL；编译退出 0 但产物不在树 = FAIL。
# 批B 判据之①（构建面）在本门执法：SSD1306 I2C 驱动 + LEDC 双轴舵机 + UART2
# 行指令面在 xtensa-esp32-espidf 可编译。判据之②（板上真跑：I2C 扫描 0x3C
# 应答、OLED 出字、五点扫描）走 README runbook 真板验收，不属 CI。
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

# ---- 甲面：xtensa 外设底座（工具链缺位 = 本地整门 SKIP / CI 即红，同 espidf-sentinel-check.sh 口径）----
cd "$root/rock3-tools/firmware/esp32-periph-base" || { echo "ERROR: 无法进入 rock3-tools/firmware/esp32-periph-base" >&2; exit 1; }
# 产物定位共享单点：target-dir 由仓根 .cargo/config.toml 移出源码区，不得写死
# crate 内 target/（否则编译成功也会被判"ELF 不在树"）。
. "$root/rock3-tools/ci/lib/cargo-artifact.sh"
. "$root/rock3-tools/ci/lib/cargo-net.sh"
. "$root/rock3-tools/ci/lib/skip.sh"

# W7-b1a 分区表核验时间锚：先于本门任何构建创建。缓存恢复的旧 partition-table.bin
# （早于锚点）不参与判定，避免"拿上一轮的绿表冒充本轮"。
part_marker=/tmp/rr3-part-marker-esp32
: > "$part_marker"

# 前置（工具链/目标/IDF/esp-clang/镜像/venv）走公共实现：两条 esp 门共用一份，
# 2026-11-27 批123 起不再各写复制体（复制造成的漏面见 esp-env.sh 头注）。
. "$root/rock3-tools/ci/lib/esp-env.sh"
rr3_esp_preflight xtensa-esp32-espidf "esp32-periph-base 门"

# ⑧pre clippy 门（2026-11-21 治理；2026-11-27 批123 起走公共实现）：以固件最全
# 特性档 autonomy,tts + all-targets 跑 -D warnings；其余档由既有五档 build/test
# 编译面覆盖。门体在 rock3-tools/ci/lib/esp-env.sh 的 rr3_esp_clippy。
if ! rr3_esp_step clippy rr3_esp_clippy esp32-periph-base /tmp/rr3-esp32-periph-clippy.log \
     --features autonomy,tts; then
  fail=1
fi

# target-dir 由仓根 .cargo/config.toml 统一到 /tmp/rr3-build（P0-5），
# 严禁在源码区留构建产物；CI 与本地同口径。
elf="$(rr3_cargo_artifact xtensa-esp32-espidf debug esp32-periph-base)" || {
  echo "FAIL  无法解析 cargo target_directory（metadata 不可用）" >&2
  exit 1
}
if rr3_esp_step debug rr3_esp_cargo; then
  if [ -f "$elf" ]; then
    echo "PASS  甲面 esp32-periph-base xtensa-esp32-espidf 构建（批B 判据之①构建面）: $elf"
  else
    echo "FAIL  编译退出 0 但 ELF 不在树: $elf" >&2
    fail=1
  fi
else
  echo "FAIL  esp32-periph-base xtensa-esp32-espidf 构建失败" >&2
  fail=1
fi

# ⑦b W4-1 I2S TX 验收档编译面（spk-tone feature；默认固件零行为变化）
rr3_esp_step spk-tone rr3_esp_build "classic spk-tone 档构建（W4-1 I2S TX 验收面）" \
  "classic spk-tone 档构建失败" --features spk-tone || fail=1

# ⑦c W3-2a 自治档编译面（autonomy feature：SNTP 对时；默认固件零行为变化）
rr3_esp_step autonomy rr3_esp_build "classic autonomy 档构建（W3-2a SNTP）" \
  "classic autonomy 档构建失败" --features autonomy || fail=1

# ⑦e ADR-0030 全链档 no-http 编译面（网络照常起，HTTP 配置面关闭；W7 探针）
nohttp_elf=""
if rr3_esp_step no-http rr3_esp_cargo --features autonomy,tts,no-http; then
  nohttp_elf="$(rr3_cargo_artifact xtensa-esp32-espidf debug esp32-periph-base)" \
    || { echo "FAIL  no-http 档无法解析 target_directory" >&2; fail=1; }
  if [ -n "${nohttp_elf:-}" ] && [ -f "$nohttp_elf" ]; then
    cp "$nohttp_elf" /tmp/rr3-build/esp32-classic-nohttp
    echo "PASS  classic autonomy+tts+no-http 档构建（W7 全链探针）"
  else
    echo "FAIL  no-http 档 ELF 不在树" >&2
    fail=1
  fi
else
  echo "FAIL  classic autonomy+tts+no-http 档构建失败" >&2
  fail=1
fi

# ⑦d W4-2 播放面编译（tts feature；与 autonomy 组合＝W6 全链固件形态；
#     与 spk-tone 互斥，故单独一条腿）
rr3_esp_step autonomy+tts rr3_esp_build "classic autonomy+tts 档构建（W4-2 播放面）" \
  "classic autonomy+tts 档构建失败" --features autonomy,tts || fail=1

# ⑦g W7-b1a 分区表落地核验（ADR-0031）：spool 分区必须出现在构建产物的
#     partition-table.bin 里。CONFIG_PARTITION_TABLE_CUSTOM 未生效时编译照绿，
#     但板上没有 spool——配置漂移必须点名，不能靠烧录后才发现。
if rr3_partition_has xtensa-esp32-espidf spool "$part_marker" \
     "$root/rock3-tools/firmware/esp32-periph-base/partitions.csv"; then
  echo "PASS  classic 分区表含 spool 条目（W7-b1a 存储承载）"
else
  echo "FAIL  classic 分区表未含 spool（查 sdkconfig.defaults CUSTOM/FILENAME 与 partitions.csv）" >&2
  fail=1
fi

# ⑧ 纯逻辑单测编译面（批N13 件一：httpd 路由/漂移/JSON 形状单测；批N14 cred
#    零回显契约单测；批N23 件一起 atoms/<名>/mech.rs 机制核单测——xtensa 目标
#    本机不可跑，--no-run 只验测试码编译；xtensa 测试 harness 执行面归真板批）
esp_test_log=/tmp/rr3-esp32-periph-test.log
if ! rr3_esp_step test-spk rr3_esp_test_build \
  "甲面单测编译（--no-run）：板侧纯逻辑层单测在编（httpd/cred + atoms 机制核）" \
  "esp32-periph-base 单测编译失败（cargo +esp test --no-run）" \
  "$esp_test_log" --features spk-tone,autonomy; then
  fail=1
fi

# ⑧b W4-2b 云 TTS/播放面测试码编译（tts 与 spk-tone 互斥，故单列一条；
#     xtensa 目标只验编译，用例执行归宿主机制核与真板）
esp_tts_test_log=/tmp/rr3-esp32-periph-tts-test.log
rr3_esp_step test-tts rr3_esp_test_build \
  "甲面 tts 档单测编译（--no-run）：cloud/playout 测试码在编" \
  "esp32-periph-base tts 单测编译失败" \
  "$esp_tts_test_log" --features autonomy,tts || fail=1

# ⑨ release 构建面（生产烧录档）：dev 档 opt-level=2 只代表开发构建，
# release 的 codegen 差异必须独立出产物证据（与 S3 门 ⑨ 同口径）。
rr3_esp_step release rr3_esp_release xtensa-esp32-espidf classic || fail=1
rel_elf="$RR3_ESP_REL_ELF"
rel_boot="$RR3_ESP_REL_BOOT"

# ⑩ 生产烧录档装配（basic 功能档 = 单文件整片镜像）：产线与无工具链机器只需
#    整片直烧 0x0，不必装 espflash/IDF。espflash 缺位按 SKIP 纪律（CI 预装 4.6.0）。
if [ -f "$rel_elf" ]; then
  merged=/tmp/rr3-build/esp32-classic-safe-merged.bin
  img_args=(--elf "$rel_elf" --chip esp32 --flash-size 4mb --out "$merged"
            --partitions "$root/rock3-tools/firmware/esp32-periph-base/partitions.csv")
  [ -n "${rel_boot:-}" ] && img_args+=(--bootloader "$rel_boot")
  rr3_esp_image classic "$merged" /tmp/rr3-esp32-merge.log \
    "$root/rock3-tools/deploy/image-esp32.sh" ${img_args[@]+"${img_args[@]}"} || fail=1
fi

rr3_esp_time_note classic
exit "$fail"
