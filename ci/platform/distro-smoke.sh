#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# distro-smoke —— 发行版快路轨冒烟（0.0.2 T5 / D8，ADR-0013 裁定 5 首证）。
#
# 单步容器（rust:bookworm，glibc 自洽）内完成：构建 → 打包器单测 → 组装注入产物 →
# rr3-pack 出 deb → dpkg -i → rrd 装配单正门冒烟（六 Rust 模块 spawn——0.0.8 批N32
# 件四起 brain 也是 Rust，随 deb 装机进 boot 队列，distro.toml 四格绑定兑现）。
# 容器无 RK3566 硬件面：装机 distro.toml 的部署真值 hal_backend=linux 在容器内
# 不可兑现（P0-3 起 supervisor 按装配单注入子进程），⑥ 前把装机副本变换为
# sim（与 rock3-tools/sim/rr3-sim::assemble 沙箱变换同一语义——仓源装配单零改，只改装机副本）。
# macOS 本机无法真装 deb（0.0.2 方案 P1）——打包器装配单测本机跑，真装只认这里（远端回执才算数）。
#
# 仅 CI 调用（需 docker）；本地想单跑装配逻辑用 rr3-pack --stage-only。
set -euo pipefail

cd "$(dirname "$0")/../../.." # 仓根

IMAGE="rust:bookworm"
# 时延数字要能被人看到（批199）：日志匿名读不到，step summary 是公开面。宿主编排：
# 容器把 timing 行写进挂载的小文件，结束后再落到 GITHUB_STEP_SUMMARY（未设置则只刷 stdout）。
SUM_FILE=$(mktemp "${TMPDIR:-/tmp}/rr3-distro-timing.XXXXXX")
trap 'rm -f "$SUM_FILE"' EXIT
docker run --rm -v "$(pwd)":/work -w /work -v "$SUM_FILE:/tmp/rr3-timing" "$IMAGE" bash -euo pipefail -c '
  # 产物统一落 /tmp：容器以 root 跑，不往挂载的仓里写 target/（避免本地残根属主文件）
  export CARGO_TARGET_DIR=/tmp/rr3-target
  REL=$CARGO_TARGET_DIR/release
  # 模块清单取仓内真值（不存在/ls 打空即失败），不再在脚本里抄六件名字。
  . rock3-tools/ci/lib/runtime-members.sh
  MODS=$(rr3_modules .)
  MODN=$(printf "%s\n" "$MODS" | wc -l | tr -d " ")

  echo "== ① 构建：rock3-base/runtime 工作区 + 全模块（${MODN}）+ rr3-ctl + rr3-ota-ctl + rr3-pack =="
  cargo build -q --locked --release --manifest-path rock3-base/runtime/Cargo.toml -p rrd
  for m in $MODS; do
    cargo build -q --locked --release --manifest-path "rock3-modules/rr3-$m/Cargo.toml"
  done
  cargo build -q --locked --release --manifest-path rock3-tools/cli/rr3-ctl/Cargo.toml
  cargo build -q --locked --release --manifest-path rock3-base/ota/rr3-ota-ctl/Cargo.toml
  cargo build -q --locked --release --manifest-path rock3-tools/cli/rr3-pack/Cargo.toml

  echo "== ② 打包器单测（D8 判据：打包脚本单测）=="
  cargo test -q --locked --manifest-path rock3-tools/cli/rr3-pack/Cargo.toml

  echo "== ③ 组装注入产物（两轨同源约定：rr3-modules/<name>/{bin,manifest.toml}）=="
  PAY=/tmp/rr3-payload
  rm -rf "$PAY"
  mkdir -p "$PAY/rr3-modules"
  cp "$REL/rrd" "$REL/rr3-ctl" "$REL/rr3-ota-ctl" "$PAY/"
  for m in $MODS; do
    mkdir -p "$PAY/rr3-modules/rr3-$m"
    cp "$REL/rr3-$m" "$PAY/rr3-modules/rr3-$m/bin"
    cp "rock3-modules/rr3-$m/module.toml" "$PAY/rr3-modules/rr3-$m/manifest.toml"
  done

  echo "== ④ rr3-pack 出 deb 并安装 =="
  ARCH=$(dpkg --print-architecture)
  VER="${RR3_DEB_VERSION:-$(cat VERSION)}"
  export RR3_DEB_VERSION="$VER"
  /tmp/rr3-target/release/rr3-pack \
    --payload "$PAY" --repo /work --arch "$ARCH" \
    --out "/tmp/rockrobot3_${VER}_${ARCH}.deb"
  dpkg -i "/tmp/rockrobot3_${VER}_${ARCH}.deb"

  echo "== ⑤ 装机位断言（rrd.service 同一组路径；点名式——败即报缺席路径与装机实况，不再裸退）=="
  # 点名断言 helper：失败打印缺席路径 + 父目录 ls + deb 清单/校验比对（装机里到底
  # 有没有）。断言集与断言语义不变——只把"哪条败了、为什么"从猜变成报。
  must_file() {
    test -f "$1" && return 0
    echo "FAIL ⑤: 缺普通文件 $1"
    ls -la "$(dirname "$1")" 2>&1 || true
    echo "--- dpkg -L 同名项（deb 数据包清单）---"
    dpkg -L rockrobot3 2>/dev/null | grep -F "$(basename "$1")" || echo "  （清单无 $(basename "$1")——deb 未含此路径）"
    echo "--- dpkg -V 校验（仅异常项）---"
    dpkg -V rockrobot3 2>&1 || true
    exit 1
  }
  must_exec() {
    test -x "$1" && return 0
    if test -e "$1"; then echo "FAIL ⑤: $1 存在但无可执行位"; ls -la "$1"; else echo "FAIL ⑤: 缺可执行 $1"; ls -la "$(dirname "$1")" 2>&1 || true; fi
    echo "--- dpkg -L 同名项（deb 数据包清单）---"
    dpkg -L rockrobot3 2>/dev/null | grep -F "$(basename "$1")" || echo "  （清单无 $(basename "$1")——deb 未含此路径）"
    exit 1
  }
  must_dir() {
    test -d "$1" && return 0
    echo "FAIL ⑤: 缺目录 $1"
    ls -la "$(dirname "$1")" 2>&1 || true
    exit 1
  }
  must_grep() {
    grep -qF "$1" "$2" && return 0
    echo "FAIL ⑤: $2 不含 [$1]（文件实况如下）"
    cat "$2" 2>&1 || true
    exit 1
  }
  must_exec /usr/bin/rrd
  must_exec /usr/bin/rr3-ctl
  must_exec /usr/bin/rr3-ota-ctl
  must_file /usr/lib/systemd/system/rrd.service
  must_dir /var/lib/rockrobot3 # postinst 建目录（RR3_DATA_DIR，0.0.6 批E-R3）
  # 注：本文件 ⑤-⑧ 整体在 docker bash -c 单引号串内，注释/文案禁用 ASCII 撇号
  # （撇号曾把 -c 串提前闭合，L93 起溢出到宿主执行——run#1-5 五连败根因）
  must_file /usr/lib/rockrobot3/profiles/variants/distro.toml
  must_file /usr/lib/rockrobot3/contracts/messaging/topics.toml
  must_file /usr/lib/rockrobot3/contracts/capability/slots.toml
  must_file /usr/lib/rockrobot3/contracts/capability/roles.toml
  must_file /usr/lib/rockrobot3/contracts/capability/devices.toml
  # 平台事实表（装载必需件，缺即拒 boot——块-15：此前装机断言看不见它缺席的洞）。
  # 册位随装配单 [platform].chip 选册（distro→rk3566）；清单真值 = rrd
  # rr3_runtime_truth_set（基-25），本断言集与 rr3-pack 打包面同单对账。
  must_file /usr/lib/rockrobot3/hardware/soc/rk3566.toml
  must_file /usr/lib/rockrobot3/hardware/machines/distro.toml
  for m in $MODS; do
    must_exec "/usr/lib/rockrobot3/modules/rr3-$m/rr3-$m"
    must_file "/usr/lib/rockrobot3/modules/rr3-$m/module.toml"
    must_file "/usr/lib/rockrobot3/modules/rr3-$m/config.toml"
  done
  must_grep "/usr/lib/rockrobot3/modules/rr3-act/rr3-act" \
    /usr/lib/rockrobot3/modules/rr3-act/module.toml # entry 已装机绝对化

  echo "== ⑥ 装机装配单 sim 变换（部署真值零改；容器无 RK3566 硬件面，见文件头）=="
  must_grep "hal_backend = \"linux\"" /usr/lib/rockrobot3/profiles/variants/distro.toml # 变换前在位
  sed -i "s/^hal_backend = \"linux\"/hal_backend = \"sim\"/" /usr/lib/rockrobot3/profiles/variants/distro.toml
  must_grep "hal_backend = \"sim\"" /usr/lib/rockrobot3/profiles/variants/distro.toml # 变换后生效

  echo "== ⑦ rrd 装配单正门冒烟（参数与 rrd.service 的 ExecStart 一致，仅套接字换测试位；RR3_DATA_DIR 同 unit Environment）=="
  SOCK=/tmp/smoke-ipc.sock
  # RR3_BRAIN_CLOUD=mock：brain 云端压成确定性行为（不发网络，与 rock3-tools/sim/rr3-sim 演练同一纪律）
  # RR3_PROBE=sim：容器是 linux 目标但**没有硬件面**——缺省探测会走五面真值探测
  # （sysfs PWM/GPIO、I2C/SPI 节点、ALSA 卡），于是 act.servo/act.led/act.relay、
  # ui.face、power.charger、audio.* 八格恒判缺，三个模块被"缺格"拒起、⑥ 的六
  # spawn 断言必红。探测档与 hal_backend 同为显式部署数据：容器无硬件可探，
  # 显式置 sim（probe.rs 文件头：sim 档只在 test 面与显式 env 里用）。
  # 流畅度基线（2026-11-27 批184）：boot 就绪此前只有 30s 等待上限，慢到 25s 也算绿。
  # 现在记下六模块 spawn 齐的时刻并按保守上限判红；数字每次打印，供发版回执对表。
  START_MS=$(date +%s%3N)
  RR3_DATA_DIR=/var/lib/rockrobot3 RR3_BRAIN_CLOUD=mock RR3_PROBE=sim /usr/bin/rrd --socket "$SOCK" \
    --contracts /usr/lib/rockrobot3/contracts \
    --profile /usr/lib/rockrobot3/profiles/variants/distro.toml >/tmp/rrd-smoke.log 2>&1 &
  RRDPID=$!
  trap "kill $RRDPID 2>/dev/null || true" EXIT

  echo "== ⑧ 冒烟断言：全模块 spawn（${MODN}，含 Rust brain）+ 0 拒 boot + 0 denied =="
  ok=""
  READY_MS=""
  for _ in $(seq 1 30); do
    n=0
    for m in $MODS; do
      grep -q "spawn rr3-$m pid=" /tmp/rrd-smoke.log && n=$((n + 1))
    done
    if [ "$n" -eq "$MODN" ]; then
      READY_MS=$(( $(date +%s%3N) - START_MS ))
      ok=1
      break
    fi
    sleep 1
  done
  if [ -z "$ok" ]; then
    echo "--- rrd 日志（spawn 不齐）---"
    cat /tmp/rrd-smoke.log
    exit 1
  fi
  # 批259 校准：首拍实测 boot_spawn6_ms=1010（job 140710054135 注解），取约 10 倍
  # 余量；旧值 20000 是"取不到数"前的保守值，只拦病态回归不拦正常抖动。
  BOOT_CEIL_MS=10000
  # 键名 boot_spawn6_ms 是公开面稳定键（历史回执与 status 敞口 29 引用），语义 =
  # 全模块 spawn 齐；模块数变化不影响键名，数值随 MODN 判据一起走。
  echo "timing boot_spawn6_ms=${READY_MS} ceiling=${BOOT_CEIL_MS}"
  echo "boot_spawn6_ms=${READY_MS} ceiling_ms=${BOOT_CEIL_MS}" >>/tmp/rr3-timing
  if [ "$READY_MS" -gt "$BOOT_CEIL_MS" ]; then
    echo "FAIL ⑧: boot 就绪 ${READY_MS}ms 超过上限 ${BOOT_CEIL_MS}ms（流畅度回归）"
    cat /tmp/rrd-smoke.log
    exit 1
  fi
  # 投递摘要行（批207）：规模与用时一条看全——缺它说明 boot 没走到 accept 边界。
  grep -q "boot 队列已投递: 已投递=${MODN} " /tmp/rrd-smoke.log || {
    echo "--- rrd 日志（缺投递摘要行）---"
    cat /tmp/rrd-smoke.log
    exit 1
  }
  if grep -q "拒绝 boot" /tmp/rrd-smoke.log; then
    echo "--- rrd 日志（出现 拒绝 boot）---"
    cat /tmp/rrd-smoke.log
    exit 1
  fi
  T0_MS=$(date +%s%3N)
  STATUS_OUT=$(/usr/bin/rr3-ctl --bus-path "$SOCK" status)
  RTT_MS=$(( $(date +%s%3N) - T0_MS ))
  echo "$STATUS_OUT" | grep -q "denied_publish = 0"
  # 批259 校准：实测 status_rtt_ms=2（同拍注解），1000ms 只拦总线卡顿/守护假死。
  STATUS_CEIL_MS=1000
  echo "timing status_rtt_ms=${RTT_MS} ceiling=${STATUS_CEIL_MS}"
  echo "status_rtt_ms=${RTT_MS} ceiling_ms=${STATUS_CEIL_MS}" >>/tmp/rr3-timing
  if [ "$RTT_MS" -gt "$STATUS_CEIL_MS" ]; then
    echo "FAIL ⑧: status 往返 ${RTT_MS}ms 超过上限 ${STATUS_CEIL_MS}ms（总线/守护卡顿）"
    exit 1
  fi

  echo "== ⑨ counters 回写断言（0.0.6 批E-R3：持久化启用 + boots 落盘）=="
  grep -q "counters 持久化已启用: /var/lib/rockrobot3/counters.json（boots 自增已回写）" /tmp/rrd-smoke.log
  test -f /var/lib/rockrobot3/counters.json
  grep -q "\"boots\"" /var/lib/rockrobot3/counters.json

  echo "distro-smoke 绿：deb 装机 → rrd 正门起全模块（${MODN}，sim 面冒烟，部署真值零改），counters 回写落盘"
'

# timing 回显 + 公开面（无 GITHUB_STEP_SUMMARY 时只回显）。
if [ -s "$SUM_FILE" ]; then
  echo "== 时延（发版回执可引用）=="
  cat "$SUM_FILE"
  # 注解面是唯一**匿名可读**通道（job 日志 403、job summary 需鉴权）：数字不落注解，
  # status 第 29 行"上限贴合实测"就永远缺证据（批258）。与 install-smoke 同通道。
  echo "::notice title=distro-smoke-timing::$(tr '\n' ' ' <"$SUM_FILE")"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
      echo ""
      echo "### distro-smoke timing"
      echo '```'
      cat "$SUM_FILE"
      echo '```'
    } >>"$GITHUB_STEP_SUMMARY"
  fi
fi
