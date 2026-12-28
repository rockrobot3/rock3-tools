#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# build-onboard —— 板上原生构建承载件（0.0.6 批F1，洞 L；R13 音频件换装）。
#
# 为什么需要它：musl 全静态与 alsa 结构性互斥（alsa-sys 绑 C libasound 动态库 + 运行时
# 插件），交叉路径不存在——真麦采集 / 真播放的音频件（rr3-sense / rr3-interact 带
# `alsa` feature）只能在**板上原生构建**。本脚本把"源码上板 → 板上取依赖 → 板上构建 →
# 产物归位 staging"四步收敛成一条链，供 pack-arm64.sh 出的 staging 树合流后板上
# `dpkg-deb --build`（装机步骤见 rock3-base/os/distro/boards/raspberry-pi-64.md）。
#
# 分工：宿主 musl 静态件（rrd / rr3-ctl / 五模块宿主构建件）仍走 pack-arm64.sh；
# 本脚本**只覆盖**音频两件（sense / interact）的 bin——先跑 pack-arm64.sh 备好 payload，
# 再跑本脚本把音频两件的 bin 换成板上原生构建件（动态 ELF + libasound）。
#
# 用法: build-onboard.sh <user@host> [out_dir] [remote_src_dir] [profile]
#   user@host       板上 SSH 目标（免密已配，如 pi@<board-ip>）
#   out_dir         pack-arm64.sh 的同一出参目录（缺省 /tmp/rr3-arm64-deploy）
#   remote_src_dir  板上源码根（缺省 ~/rockrobot3-src）
#
# 前置门（任一不过即点名退出）：板上 cargo/rustc（rustup）且 rustc ≥1.82（workspace 锁
# 解锁门）、`libasound2-dev` + `pkg-config`（Debian 系：sudo apt-get install -y
# libasound2-dev pkg-config）。
set -euo pipefail

cd "$(dirname "$0")/../.." # 仓根

# 板侧 target 根不得落在源码同步树内（S49-442，规范 8a：源码区不落构建产物；
# rsync 的 `--exclude target/` 还会让树内旧产物永久残留）。判据单点，供自检与主流程共用。
rr3_tgt_chk() { # <target 根> <源码根>
  case "${1%/}/" in
    "${2%/}"/*) echo "FAIL  板侧 target 根 $1 落在源码区 $2 内（规范 8a：源码区不落构建产物）" >&2; return 1 ;;
  esac
}
# 自检：shim ssh 模拟板上产物缺位 / 新鲜度门 ssh 失败（S49-515），断言点名归因。
rr3_onb_st() {
  local t="$1" mode="$2" out rc=0
  mkdir -p "$t/bin"
  printf '#!/bin/sh\ncase "$*" in\n*"rustc --version"*) echo "rustc 1.82.0 (st)"; exit 0 ;;\n*"test -x"*) [ "$RR3_ST_MODE" = missing ] && exit 1; exit 0 ;;\n*"-newer"*) [ "$RR3_ST_MODE" = sshfail ] && exit 255; exit 0 ;;\nesac\nexit 0\n' >"$t/bin/ssh"
  printf '#!/bin/sh\nexit 0\n' >"$t/bin/rsync"
  chmod +x "$t/bin/ssh" "$t/bin/rsync"
  out=$(RR3_ST_MODE="$mode" PATH="$t/bin:$PATH" bash "$0" stub@host "$t/out" "$t/src" distro 2>&1) || rc=$?
  case "$mode" in
    missing) [ "$rc" -eq 1 ] && grep -qF '板上产物缺位' <<<"$out" && grep -qF 'rr3-brain' <<<"$out" ;;
    sshfail) [ "$rc" -eq 1 ] && grep -qF '新鲜度门 ssh 失败' <<<"$out" ;;
  esac
}
if [ "${1:-}" = "--self-test" ]; then
  rr3_tgt_chk /tmp/rr3-build '~/rockrobot3-src' || exit 1
  if rr3_tgt_chk '~/rockrobot3-src/target' '~/rockrobot3-src' 2>/dev/null; then
    echo "FAIL  build-onboard self-test/源码区内 target 未拒" >&2
    exit 1
  fi
  if rr3_tgt_chk '~/rockrobot3-src/target/' '~/rockrobot3-src/' 2>/dev/null; then
    echo "FAIL  build-onboard self-test/尾斜杠源码区内 target 未拒" >&2
    exit 1
  fi
  st=$(mktemp -d "${TMPDIR:-/tmp}/rr3-onb-st.XXXXXX") || exit 1
  trap 'rm -rf "$st"' EXIT
  for mode in missing sshfail; do
    if ! rr3_onb_st "$st/$mode" "$mode"; then
      echo "FAIL  build-onboard self-test/${mode} 未点名归因（缺位须点「板上产物缺位」，ssh 断须点「新鲜度门 ssh 失败」）" >&2
      exit 1
    fi
  done
  echo "PASS  build-onboard 自检 5/5（源码区内 target 拒；区外放行；尾斜杠同拒；产物缺位与 ssh 断点名）"
  exit 0
fi

HOST="${1:-}"
PROFILE="${4:-}"
OUT="${2:-/tmp/rr3-arm64-deploy}"
RMT_SRC="${3:-~/rockrobot3-src}"
PAY="$OUT/payload"
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；板 ${HOST:-未定}；输出 ${OUT}）" >&2' ERR

if [ -z "$HOST" ]; then
  echo "用法: build-onboard.sh <user@host> [out_dir] [remote_src_dir] [profile]" >&2
  exit 2
fi

# 远端命令统一走登录 shell 的 PATH（非交互 ssh 默认不带 ~/.cargo/bin）
rrun() { ssh "$HOST" "export PATH=\$HOME/.cargo/bin:\$PATH; $1"; }

echo "== ① 板上依赖门（cargo/rustc ≥1.82 + alsa 开发件）=="
if ! rrun 'command -v cargo >/dev/null && cargo --version && rustc --version'; then
  echo "板上缺 cargo/rustc：装 rustup（https://rustup.rs）" >&2
  exit 1
fi
ver="$(rrun 'rustc --version')"
# 数值比较（awk 拆主次版本；字符串比较会把 1.9 误判 > 1.82）
if ! printf '%s\n' "$ver" | awk '{split($2,a,"."); exit !(a[1]>1 || (a[1]==1 && a[2]>=82))}'; then
  echo "板上 rustc < 1.82（workspace 锁解锁门未过）：rustup 升级 aarch64，或转备选 gnu 自产 sysroot（R13）" >&2
  exit 1
fi
if ! rrun 'pkg-config --exists alsa && pkg-config --modversion alsa'; then
  echo "板上缺 alsa 开发件：sudo apt-get install -y libasound2-dev pkg-config" >&2
  exit 1
fi

echo "== ② 源码同步（rsync 排除 target/、.git/ 与四个 ESP32 宿主工具目录——板上构建闭包只含 rock3-base/+rock3-modules/，0.0.6 批F5 收口批收窄）=="
# **2026-10-31 事故与修法（本脚本最贵的一课）**：`rsync -a` 保留 mtime，而 target/
# 被 --exclude 排除、板上旧产物**永不清理**；当仓库文件的 mtime 比板上旧产物旧
# （git 检出/同步时间早于某次板上构建）时，cargo 的 mtime 指纹判定"源码未变"
# → **静默复用陈旧编译物**。当日实证：payload 里的 brain/interact 是 10-26 的
# 旧二进制，与当日新 rrd 的帧语义不兼容，表现为"注册回复到 128B 帧头即断流"
# （strace 取证见 status.md U 轮④）——排查方向被误导了整整一轮。
# 修法两层：① 同步后**强制刷新源码 mtime**（touch 全部 .rs/Cargo.*），让 cargo
# 必须重算指纹；② 构建后加**新鲜度门禁**：二进制早于任一源码即点名失败。
# 与之配套的判据：本脚本永不信任 target/ 的存在，只信任 mtime 与源码的新旧关系。
rsync -a --checksum --delete \
  --exclude 'target/' --exclude '.git/' \
  --exclude 'rock3-tools/firmware/esp32-periph-base/' --exclude 'rock3-tools/firmware/espidf-sentinel/' \
  --exclude 'rock3-tools/firmware/espidf-std-hello/' --exclude 'rock3-tools/firmware/esp32-uart-echo/' \
  ./ "$HOST:$RMT_SRC/"
echo "-- 刷新源码 mtime（防 cargo 复用陈旧产物）"
rrun "find $RMT_SRC/rock3-base $RMT_SRC/rock3-modules \\( -name '*.rs' -o -name 'Cargo.toml' -o -name 'Cargo.lock' \\) | xargs -r touch"

echo "== ③ 依赖通道（板上有外网则直连 crates.io；无外网则预置 vendor）=="
# 仓库根无 Cargo.toml（分立 workspace 布局：rock3-base/runtime、rock3-modules/*、rock3-tools/* 各自独立，
# 首跑真板踩实）——对本脚本 ④ 实际构建的三个 manifest 各自 fetch
for m in brain sense interact; do
  if ! rrun "cd $RMT_SRC/rock3-modules/rr3-$m && cargo fetch --locked"; then
    echo "cargo fetch 失败（rr3-${m}）：板无外网时在宿主 \`cargo vendor --versioned-dirs <vendor_dir>\`，" >&2
    echo "把 vendor/ 与指向它的 .cargo/config.toml 一并同步上板，或改用有网环境后重跑。" >&2
    exit 1
  fi
done

echo "== ④ 板上原生构建（sense/interact 带 alsa feature；brain 带 TLS——ureq+rustls(ring) 需要 C 工具链，宿主 musl 交叉结构性不覆盖，2026-10-31 定案归板上）=="
# 仓根 .cargo/config.toml 把 target-dir 移出源码区（/tmp/rr3-build）；板上同步会
# 带上该配置，若沿用各模块 target/ 路径会读到**陈旧产物**（2026-11-09 实录：
# 取回的是 10-31 的 interact，缺 periph_uart 键，真机拒启）。这里显式指定
# 板侧 target 根（源码区外，S49-442）：产物路径可预期、不落源码树。
RMT_TARGET="/tmp/rr3-build"
rr3_tgt_chk "$RMT_TARGET" "$RMT_SRC" || exit 1
rrun "cd $RMT_SRC && CARGO_TARGET_DIR=$RMT_TARGET cargo build --locked --release --manifest-path rock3-modules/rr3-brain/Cargo.toml"
for m in sense interact; do
  echo "-- rr3-$m"
  rrun "cd $RMT_SRC && CARGO_TARGET_DIR=$RMT_TARGET cargo build --locked --release --features alsa --manifest-path rock3-modules/rr3-$m/Cargo.toml"
done

echo "== ⑤ 产物归位 staging（payload/rr3-modules/<name>/bin）=="
# 新鲜度门禁（2026-10-31 事故后加，见 ② 注）：产物必须比任一源文件新，否则
# "构建成功"只是假象——cargo 复用了陈旧对象。门禁失败即点名退出，不出旧包。
# 归因门（S49-515）：先确认板上产物在位——缺位时旧写法 find -newer 报错被
# `|| true` 吞掉、stale 为空照放行，失败拖到后面 rsync 拉取只剩 ERR 噪声；新鲜度
# 查询本身 ssh 断（rc 255）同样被吞成"新鲜"（fail-open）——两路都改为点名退出。
for m in brain sense interact; do
  rrun "test -x $RMT_TARGET/release/rr3-$m" || {
    echo "rr3-$m 板上产物缺位: ${RMT_TARGET}/release/rr3-${m}（④ 板上构建未产出——查板上 cargo 输出）" >&2
    exit 1
  }
  stale="$(rrun "find $RMT_SRC/rock3-base $RMT_SRC/rock3-modules \\( -name '*.rs' -o -name 'Cargo.toml' -o -name 'Cargo.lock' \\) -newer $RMT_TARGET/release/rr3-$m | head -3")" || {
    echo "rr3-$m 新鲜度门 ssh 失败（无法确认产物比源码新）——拒出包" >&2
    exit 1
  }
  if [ -n "$stale" ]; then
    echo "rr3-$m 产物陈旧（比源码旧）——拒出包。新于产物的源文件：" >&2
    printf '%s\n' "$stale" >&2
    exit 1
  fi
done
for m in brain sense interact; do
  mkdir -p "$PAY/rr3-modules/rr3-$m"
  rsync "$HOST:$RMT_TARGET/release/rr3-$m" "$PAY/rr3-modules/rr3-$m/bin"
done

echo "== ⑥ 板上构建件断言（动态 ELF aarch64；音频两件 ldd 含 libasound）=="
for m in brain sense interact; do
  bin="$PAY/rr3-modules/rr3-$m/bin"
  file "$bin" | grep -q "ELF 64-bit.*ARM aarch64" # 板上原生构建件是 aarch64 ELF
  if file "$bin" | grep -q "statically linked"; then
    echo "rr3-$m 是静态产物（应为动态链——板上构建未生效？）" >&2
    exit 1
  fi
done
for m in sense interact; do
  rrun "ldd $RMT_TARGET/release/rr3-$m" | grep -q libasound
done

echo "== ⑦ 装机面 config 漂移报告（非阻断；批N38 件二）=="
# 为什么非阻断：本脚本只出 payload，装机（dpkg -i）在其后——此刻漂移属正常。判据单点
# 在 verify-board-config.sh（sha256 逐文件），本处只作**报告**；装机完成后按 boards §10
# 步④ 重跑同一工具，那时漂移即真问题（仓内 config 已改而板上没铺 → 静默旧档生效）。
set +e
# 给了结 profile 就只比该档（避免全档模式在单档板上刷出成片 MISS 噪音）；
# 未给仍跑全档——多档镜像自测口径。
if [ -n "${PROFILE}" ]; then
  bash rock3-tools/deploy/verify-board-config.sh --repo . --remote "$HOST" --profile "${PROFILE}"
else
  bash rock3-tools/deploy/verify-board-config.sh --repo . --remote "$HOST"
fi
set -e

echo "payload 音频件已换成板上原生构建件: $PAY"
echo "下一步：在主 staging 树合流后板上 dpkg-deb --build（见 boards/raspberry-pi-64.md）"