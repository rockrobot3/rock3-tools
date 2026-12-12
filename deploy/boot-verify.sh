#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# boot-verify —— 烧录后 boot 自证自动化（status.md #28 施工半边）。
#
# 为什么需要它：flash-artifact.sh 的烧录链（构建→制品→校验→烧录）码面闭环后，
# 最后一手"烧成功了"靠人工盯串口——产线量级不可支撑。本脚本把"串口取 boot
# 报告 → 按判据打分"固化成命令：真板路径 `--port` 抓一段 UART 输出再走同一
# 打分单点；无板机器（CI）用 `--self-test` 验判据本体，判据词形与固件源码
# 逐条对表，固件改横幅/就绪行措辞时自检当场红。
#
# 判据词形真值源（esp32-periph-base/src，改词形须同批对表）：
#   [periph] surface=esp-rs-std …      ← boot/report.rs boot_banner（横幅 1 行）
#   [periph] chip=esp32|esp32s3 …      ← boot/report.rs 芯片点名行
#   READY periph-base …                ← commands.rs 控制面就绪行
#   [periph] 启动失败：/ 显式停机：     ← boot.rs fail-honest 臂（fail-closed 判红）
#
# 自检样本是词形 fixture（逐行注明源码出处），不是真板实录——真板一次
# `--port` 全绿回执归 #28 敞口，本脚本不冒领。
#
# 用法:
#   bash boot-verify.sh --score <报告文件> --chip esp32|esp32s3   # 打分单点
#   bash boot-verify.sh --port <dev> [--seconds N] --chip <chip>  # 真板: 抓串口再打分
#   bash boot-verify.sh --self-test                               # 判据四例自检
set -euo pipefail
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}）" >&2' ERR

GRAB_SECONDS=15
chip=""
score_file=""
port=""
selftest=0

usage() {
  cat <<'EOF'
用法:
  bash rock3-tools/deploy/boot-verify.sh --score <报告文件> --chip esp32|esp32s3
  bash rock3-tools/deploy/boot-verify.sh --port <dev> [--seconds 15] --chip <chip>
  bash rock3-tools/deploy/boot-verify.sh --self-test
EOF
  exit "${1:-2}"
}

# 打分单点（策略面唯一落点）：四条判据逐条点名，任一未过 rc=1。
# 真板路径与自检共用本函数——自检修的是真板走的同一段判据。
score_boot_report() {
  local file="$1" want="$2" ok=0 total=4
  [ -f "$file" ] || { echo "ERROR: boot 报告不存在: $file" >&2; return 1; }
  echo "== boot 报告判分（#28）：report=$file chip=$want =="
  local line
  if line=$(grep -m1 '\[periph\] surface=esp-rs-std' "$file"); then
    echo "✓ boot 横幅在场: $line"
    ok=$((ok + 1))
  else
    echo "✗ boot 横幅缺席（surface=esp-rs-std；固件 boot_banner 未打出）"
  fi
  if line=$(grep -m1 'READY periph-base' "$file"); then
    echo "✓ 控制面就绪行在场: $line"
    ok=$((ok + 1))
  else
    echo "✗ 控制面就绪行缺席（READY periph-base；命令面未起）"
  fi
  if line=$(grep -m1 "\[periph\] chip=${want} " "$file"); then
    echo "✓ 芯片点名与 --chip 一致: $line"
    ok=$((ok + 1))
  else
    echo "✗ 芯片点名缺席或与 --chip=${want} 不符（烧错芯片固件即在此红）"
  fi
  if grep -q '启动失败\|显式停机' "$file"; then
    grep -m2 '启动失败\|显式停机' "$file" | sed 's/^/✗ 失败面行: /'
  else
    echo "✓ 失败面零命中（无 启动失败/显式停机 行）"
    ok=$((ok + 1))
  fi
  if [ "$ok" -eq "$total" ]; then
    echo "PASS  boot 自证 ${ok}/${total} 判据全过"
    return 0
  fi
  echo "FAIL  boot 自证 ${ok}/${total} 判据未过（rc=1）" >&2
  return 1
}

# 真板路径：抓 GRAB_SECONDS 秒 UART 原始字节再走打分单点。烧录复位后固件
# 即打横幅，boot 面输出在这段窗口内齐；抓取失败 fail-closed。
grab_port_and_score() {
  [ -e "$port" ] || { echo "ERROR: 串口不存在: $port" >&2; exit 1; }
  local grab="/tmp/rr3-boot-report.$$"
  echo "== 抓取 boot 报告：${port}（${GRAB_SECONDS}s，波特率随固件 console）=="
  if ! timeout "$GRAB_SECONDS" cat "$port" >"$grab"; then
    # timeout 到点 SIGTERM/退出码 124 是预期收尾；其余真失败不吞。
    local rc=$?
    [ "$rc" -ne 124 ] && [ "$rc" -ne 143 ] && {
      echo "ERROR: 串口抓取失败 rc=${rc}（查占用/波特率/供电）" >&2
      rm -f "$grab"
      exit 1
    }
  fi
  [ -s "$grab" ] || { echo "ERROR: 抓取窗口内零字节（板未复位或波特率不符）" >&2; rm -f "$grab"; exit 1; }
  local rc=0
  score_boot_report "$grab" "$chip" || rc=1
  echo "boot 报告留档: $grab"
  return "$rc"
}

# 自检五例（判据本体，CI 可跑）：fixture 行逐条出自固件源码词形——
#   surface 行 ← boot/report.rs:34；chip 行 ← report.rs:44（esp32 特征）；
#   READY 行 ← commands.rs:91；运行面行 ← runtime.rs:37；
#   启动失败行 ← boot.rs:295。例⑤把"词形改须对表"从纪律升级为机制执法。
fixture_ok() {
  cat <<'EOF'
[periph] surface=esp-rs-std crate=esp32-periph-base oled=i2c0 servo=ledc rail=adc1 cmd=uart2@230400 line+frame planes=ctrl+runtime serial-servo n20-live
[periph] console=uart0@115200 secondary=none（读到本行即日志口正确）
[periph] chip=esp32 pins=classic
[periph] 运行面线程起（独占 I2C0 + LEDC；表情/舵机/扫描全在此面）
READY periph-base v0.4.0 ctrl/runtime split + serial-servo + baud230400 (type HELP for commands)
EOF
}

self_test() {
  local tmp total=0
  tmp=$(mktemp)
  trap 'rm -f "$tmp" "$tmp.neg1" "$tmp.neg2" "$tmp.neg3"' RETURN

  fixture_ok >"$tmp"
  score_boot_report "$tmp" esp32 >/dev/null 2>&1 \
    || { echo "FAIL  自检①正例未过（判据对词形过严）" >&2; return 1; }
  echo "PASS  ① 正例（横幅+就绪+chip+失败面零命中）判 PASS"
  total=$((total + 1))

  fixture_ok | grep -v 'READY periph-base' >"$tmp.neg1"
  score_boot_report "$tmp.neg1" esp32 >/dev/null 2>&1 \
    && { echo "FAIL  自检②缺 READY 行竞判 PASS（就绪判据失明）" >&2; return 1; }
  echo "PASS  ② 缺就绪行判红"
  total=$((total + 1))

  { fixture_ok; echo '[periph] 启动失败：oled_init'; } >"$tmp.neg2"
  score_boot_report "$tmp.neg2" esp32 >/dev/null 2>&1 \
    && { echo "FAIL  自检③含启动失败行竞判 PASS（失败面失明）" >&2; return 1; }
  echo "PASS  ③ 含启动失败行判红（fail-honest 臂进判据）"
  total=$((total + 1))

  fixture_ok >"$tmp.neg3"
  score_boot_report "$tmp.neg3" esp32s3 >/dev/null 2>&1 \
    && { echo "FAIL  自检④chip 失配竞判 PASS（烧错固件面失明）" >&2; return 1; }
  echo "PASS  ④ chip 失配判红（esp32 报告 vs --chip esp32s3）"
  total=$((total + 1))

  # 判据词形与固件源码在场对拍（批932）：头注释的"改词形须同批对表"从纪律升级
  # 为机制执法——固件改横幅/就绪/失败面措辞而本脚本未跟时，源码 grep 缺席即红，
  # 不必等真板 --port 才发现判据失明。
  root="$(git rev-parse --show-toplevel 2>/dev/null)" \
    || { echo "FAIL  自检⑤不在 git 仓库内（词形对表需仓根）" >&2; return 1; }
  fw="$root/rock3-tools/firmware/esp32-periph-base/src"
  for w in "surface=esp-rs-std" "READY periph-base" "chip=esp32 " "chip=esp32s3 " \
    "启动失败" "显式停机"; do
    grep -rqF "$w" "$fw/boot/report.rs" "$fw/boot.rs" "$fw/commands.rs" \
      || { echo "FAIL  自检⑤判据词形『${w}』在固件源码缺席（词形漂移，须同批对表）" >&2; return 1; }
  done
  echo "PASS  ⑤ 判据词形与固件源码在场对表（六词形全在场）"
  total=$((total + 1))

  echo "PASS  boot-verify 自检 ${total}/5 例全过"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --score) score_file="${2:?--score 缺参数}"; shift 2 ;;
    --port) port="${2:?--port 缺参数}"; shift 2 ;;
    --chip) chip="${2:?--chip 缺参数}"; shift 2 ;;
    --seconds) GRAB_SECONDS="${2:?--seconds 缺参数}"; shift 2 ;;
    --self-test) selftest=1; shift ;;
    -h|--help) usage 0 ;;
    *) echo "ERROR: 未知参数 $1" >&2; usage ;;
  esac
done

if [ "$selftest" -eq 1 ]; then
  self_test
  exit $?
fi
if [ -n "$port" ] && [ -n "$score_file" ]; then
  echo "ERROR: --port 与 --score 互斥（真板抓取与打分单点两用）" >&2
  exit 2
fi
if [ -n "$port" ]; then
  [ -n "$chip" ] || { echo "ERROR: --port 路径需 --chip" >&2; exit 2; }
  grab_port_and_score
elif [ -n "$score_file" ]; then
  [ -n "$chip" ] || { echo "ERROR: --score 路径需 --chip" >&2; exit 2; }
  score_boot_report "$score_file" "$chip"
else
  usage 2
fi
