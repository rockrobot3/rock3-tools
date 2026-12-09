#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# esp 专用门公共环境（机制单点）：工具链/目标/IDF/esp-clang 前置、镜像与 venv 兼容、
# clippy -D warnings 腿。两条 esp 门（classic / S3）只保留各自的构建腿——
# 此前 65 行前置判据是两份复制体（2026-11-27 批123 收敛；复制体的直接后果是
# S3 门漏掉了 classic 已有的 clippy 腿，构建面绿而告警面零覆盖）。
#
# 用法（调用方已 `cd` 到固件工程目录并 source skip.sh / cargo-artifact.sh）：
#   . "$root/rock3-tools/ci/lib/esp-env.sh"
#   rr3_esp_preflight <target> <门名> [mcu]
#   rr3_esp_clippy <门名> <日志> [cargo clippy 选项…]
#   rr3_esp_step <短名> <命令…>   # 逐档计时（观测，不进判据）
#   rr3_esp_time_note <门名>       # 汇总成一条公开 notice（批729）
#
# 依赖：rr3_skip（skip.sh）、rr3_esp_clang_lib（cargo-artifact.sh）。

# 逐档耗时账（批729）：job 日志匿名不可读（403），耗时只能走注解面公开；标签用
# 稳定短名（clippy / debug / spk-tone / autonomy / no-http / act 等），跨拍可对账。
# 只观测、不参与任何判据——某档变慢不会改变门禁结论。
RR3_ESP_T0=$(date +%s)
RR3_ESP_TIMES=""
rr3_esp_time() {
  local label="$1" t0="$2"
  RR3_ESP_TIMES="${RR3_ESP_TIMES}${RR3_ESP_TIMES:+ }${label}=$(( $(date +%s) - t0 ))s"
}
# 包住一次构建并记时；退出码原样交回（判据仍由被包命令决定）。
rr3_esp_step() {
  local label="$1" t0 rc
  shift
  t0=$(date +%s)
  "$@"; rc=$?
  rr3_esp_time "$label" "$t0"
  return "$rc"
}
rr3_esp_time_note() {
  echo "::notice title=esp-build-time::$1 total=$(( $(date +%s) - RR3_ESP_T0 ))s ${RR3_ESP_TIMES}"
}

# 前置四查：工具链 / rust-src / 目标三元组 / ldproxy。任一缺位走 rr3_skip
# （本地 SKIP、CI 即红）——缺的是门禁覆盖，不是环境噪音。
rr3_esp_toolchain() {
  local target="$1" gate="$2" sysroot
  if ! rustup toolchain list 2>/dev/null | grep -q '^esp'; then
    rr3_skip "esp 工具链未安装（rustup toolchain list 无 'esp'）——${gate}不执行"
  fi
  sysroot="$(rustc +esp --print sysroot 2>/dev/null)" || {
    rr3_skip "esp 工具链 rustc 不可用（rustc +esp 失败）——${gate}不执行"
  }
  if [ ! -d "${sysroot}/lib/rustlib/src/rust" ]; then
    rr3_skip "esp 工具链缺 rust-src 源码树（build-std 依赖）——${gate}不执行"
  fi
  # 目标由 esp fork rustc 内置 target spec 提供（build-std 从 rust-src 编译，
  # 自定义工具链不会出现 lib/rustlib/<target> 目录，故查 target-list）。
  if ! rustc +esp --print target-list 2>/dev/null | grep -qx "${target}"; then
    rr3_skip "esp 工具链不认 ${target} 目标——${gate}不执行"
  fi
  if ! command -v ldproxy >/dev/null 2>&1; then
    rr3_skip "ldproxy 未安装（cargo install ldproxy）——${gate}不执行"
  fi
  # 关于 `-Cpanic=immediate-abort` 的探针（批696 试做、批697 撤回）：曾在此处用
  # `rustc +esp -Cpanic=immediate-abort …` 预判工具链是否支持该值，把落后的工具链
  # 归入 SKIP 族以免十几条腿各报一次同根因。实测两处都误判——CI 的真实构建用同一
  # 组 flag 是绿的，探针却判红（裸 rustc 的 panic 策略校验与 cargo 构建上下文不同，
  # 带不带 `--target` 都一样），连出两次假红。**结论：这种"先预判再决定跑不跑"的
  # 探针不放行**——判据交给真实构建，红了自然有 rustc 原文与行号。
}

# IDF 面：本地克隆 + esp-clang（bindgen 需 Xtensa 后端）。
rr3_esp_idf() {
  local gate="$1"
  if [ ! -f "$HOME/.espressif/frameworks/esp-idf-v5.2.2/tools/idf.py" ]; then
    rr3_skip "ESP-IDF v5.2.2 本地克隆缺位——${gate}不执行"
  fi
  export IDF_PATH="$HOME/.espressif/frameworks/esp-idf-v5.2.2"
  if ! rr3_esp_clang_lib >/dev/null; then
    rr3_skip "esp-clang 缺位（~/.espup/esp-clang 无 libclang.dylib/.so）——${gate}不执行"
  fi
}

# 兼容入口：工具链 + IDF 两面都要的门（esp-idf std 档）用它。
rr3_esp_ready() {
  rr3_esp_toolchain "$1" "$2"
  rr3_esp_idf "$2"
}

# 构建环境：镜像注入（仓库源不硬编码镜像）+ pip 超时 + venv dist-info 兼容
# （pip≥24 规范化目录名，py3.9 importlib.metadata 按 dir stem 严格匹配点号名 →
# idf-component-manager 依赖检查误报 not found → CMake Python 检查退 255）。
rr3_esp_env() {
  export IDF_GITHUB_ASSETS=dl.espressif.com/github_assets
  # pip 源按环境分策略（批573）：embuild 每次构建都重跑 install-python-env，
  # 该步走 pip——GitHub runner 不在国内，国内镜像一旦被限流/屏蔽，整条 ESP 腿红在
  # esp-idf-sys build script（2026-12-02 00:31Z 起两连红，此前 30 分钟的 run 仍绿
  # → 外部源抖动）。CI 显式用官方 PyPI；本地默认国内镜像加速。显式 PIP_INDEX_URL
  # 永远优先（用户/流水线可覆盖）。
  if [ -z "${PIP_INDEX_URL:-}" ]; then
    if [ -n "${CI:-}" ]; then
      export PIP_INDEX_URL="https://pypi.org/simple"
    else
      export PIP_INDEX_URL="https://mirrors.cloud.tencent.com/pypi/simple"
    fi
  fi
  export PIP_DEFAULT_TIMEOUT=60
  local sp d
  sp=".embuild/espressif/python_env/idf5.2_py3.9_env/lib/python3.9/site-packages"
  for d in "${sp}"/ruamel_yaml-*.dist-info; do
    if [ -d "$d" ]; then
      mv "$d" "${d/ruamel_yaml-/ruamel.yaml-}"
      echo "PASS  venv dist-info 兼容改名: ${d##*/} → ruamel.yaml-*"
    fi
  done
}

# 前置总入口：ready → env → 可选芯片档 MCU（覆盖 .cargo/config.toml [env]，
# 外部显式值优先，故只在调用方指定时 export）。
rr3_esp_preflight() {
  local target="$1" gate="$2" mcu="${3:-}"
  rr3_esp_ready "${target}" "${gate}"
  rr3_esp_env
  if [ -n "${mcu}" ]; then
    export MCU="${mcu}"
  fi
}

# 仓库镜像参数（单点，批696）：凡 esp 的 cargo 调用都带这两行 rsproxy 稀疏索引。
# 此前两门十余处各抄一份——改镜像要逐处对，漏一处就是"某档悄悄走 crates.io"。
RR3_ESP_MIRROR=(
  --config 'source.crates-io.replace-with="rsproxy-sparse"'
  --config 'source.rsproxy-sparse.registry="sparse+https://rsproxy.cn/index/"'
)

# 测试目标的 RUSTFLAGS（单点）：panic=abort 下测试 harness 的唯一合法形状，
# 缺 `-Zpanic_abort_tests` 时 rustc 直接拒编。RUSTFLAGS 会**整体覆盖**
# .cargo/config.toml 的 target rustflags，故整条重写（三处同值必须同批改）。
RR3_ESP_TEST_RF="--cfg espidf_time64 -Zunstable-options -Cpanic=immediate-abort -Zpanic_abort_tests"

# 构建执行面（不打印）：给调用方自己决定 PASS 文案与产物判据（ELF 在不在树
# 是调用方的事实）。返回 cargo 的退出码。
rr3_esp_cargo() {
  cargo +esp build --locked "$@" "${RR3_ESP_MIRROR[@]}"
}

# 构建一档（打印 PASS/FAIL）：<PASS 文案> <FAIL 点名> [cargo 选项…]。
rr3_esp_build() {
  local ok="$1" bad="$2"
  shift 2
  if rr3_esp_cargo "$@"; then
    echo "PASS  ${ok}"
    return 0
  fi
  echo "FAIL  ${bad}" >&2
  return 1
}

# 测试码编译一档：<PASS 文案> <FAIL 点名> <日志> [cargo 选项…]。失败时压成单行
# 注解（GitHub 会把多行注解拆散并截断）+ 末三行原文。
rr3_esp_test_build() {
  local ok="$1" bad="$2" log="$3"
  shift 3
  if RUSTFLAGS="${RR3_ESP_TEST_RF}" cargo +esp test --locked --no-run "$@" \
       "${RR3_ESP_MIRROR[@]}" >"${log}" 2>&1; then
    echo "PASS  ${ok}"
    return 0
  fi
  local errs
  errs=$(grep -E "error(\[|:)|panicked at" "${log}" | head -4 | tr '\n' ' ')
  echo "FAIL  ${bad}: ${errs:0:900}" >&2
  tail -3 "${log}" >&2
  return 1
}

# release 构建 + bootloader 同树校验（两芯片同判据，批696 收敛）：<target> <标签>
# [cargo 选项…]。产物写 RR3_ESP_REL_ELF / RR3_ESP_REL_BOOT 供整片装配用。
# 解析 target_directory 失败即退出——后续所有判据（ELF 在不在树、bootloader、
# 整片镜像）都建立在它上面，继续跑只会产出一串连带假红。
RR3_ESP_REL_ELF=""
RR3_ESP_REL_BOOT=""
rr3_esp_release() {
  local target="$1" tag="$2"
  shift 2
  RR3_ESP_REL_ELF="$(rr3_cargo_artifact "$target" release esp32-periph-base)" || {
    echo "FAIL  无法解析 cargo target_directory（metadata 不可用）" >&2
    exit 1
  }
  if ! rr3_esp_cargo --release --target "$target" "$@"; then
    echo "FAIL  ${tag} release 构建失败" >&2
    return 1
  fi
  if [ ! -f "$RR3_ESP_REL_ELF" ]; then
    echo "FAIL  ${tag} release 编译退出 0 但 ELF 不在树: $RR3_ESP_REL_ELF" >&2
    return 1
  fi
  echo "PASS  ${tag} release 构建: $RR3_ESP_REL_ELF"
  if ! RR3_ESP_REL_BOOT="$(rr3_idf_bootloader "$RR3_ESP_REL_ELF")"; then
    echo "FAIL  ${tag} release bootloader 不在产出树（发布集缺件）" >&2
    return 1
  fi
  if [ "$(head -c 1 "$RR3_ESP_REL_BOOT" | od -An -tx1 | tr -d ' \n')" != "e9" ]; then
    echo "FAIL  ${tag} release bootloader magic≠e9: $RR3_ESP_REL_BOOT" >&2
    return 1
  fi
  echo "PASS  ${tag} release bootloader 同树: $RR3_ESP_REL_BOOT"
}

# 整片镜像装配（判据面）：<标签> <产物> <日志> <image-esp32.sh> [装配参数…]。
# espflash 缺位按 SKIP 纪律（CI 预装 4.6.0）——工具缺失不是装配失败，两者分开报。
rr3_esp_image() {
  local tag="$1" out="$2" log="$3" script="$4"
  shift 4
  if ! command -v espflash >/dev/null 2>&1; then
    rr3_skip "espflash 缺位——整片镜像装配不执行"
  fi
  if bash "$script" "$@" >"$log" 2>&1; then
    echo "PASS  ${tag} 整片镜像: ${out}（$(wc -c <"$out" | tr -d ' ') B，直烧 0x0）"
    return 0
  fi
  echo "FAIL  ${tag} 整片镜像装配失败" >&2
  tail -5 "$log" >&2
  return 1
}

# clippy 腿（现有机制，不是新门）：esp fork 工具链自带 clippy，以固件最全特性档
# all-targets 跑 -D warnings。测试目标在 panic=abort 下必须带 -Zpanic_abort_tests
# （与单测编译同口径，否则 clippy 直接拒编测试目标）；RUSTFLAGS 会覆盖 config 的
# target rustflags，故整条重写。
rr3_esp_clippy() {
  local gate="$1" log="$2"
  shift 2
  if ! cargo +esp clippy --version >/tmp/rr3-esp-clippy-ver 2>&1; then
    echo "FAIL  esp clippy 不可用（esp 工具链缺 clippy 组件）: $(tail -1 /tmp/rr3-esp-clippy-ver)" >&2
    return 1
  fi
  if RUSTFLAGS="${RR3_ESP_TEST_RF}" cargo +esp clippy --locked --all-targets "$@" \
       "${RR3_ESP_MIRROR[@]}" \
       -- -D warnings >"${log}" 2>&1; then
    echo "PASS  ${gate} clippy -D warnings（all-targets）"
    return 0
  fi
  local errs
  errs=$(grep -A1 -E '^error' "${log}" | head -12 | tr '\n' '|' | cut -c1-900)
  echo "FAIL  ${gate} clippy -D warnings: ${errs}" >&2
  tail -3 "${log}" >&2
  return 1
}
