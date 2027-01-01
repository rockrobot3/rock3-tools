#!/usr/bin/env bash
# legacy-map: 新入口见 rock3-contracts/deploy/legacy-flash-map.toml（rr3-flash）
# SPDX-License-Identifier: Apache-2.0
# boot-verify —— 烧录后 boot 自证自动化（status.md #28 施工半边）。
#
# 为什么需要它：flash-artifact.sh 的烧录链（构建→制品→校验→烧录）码面闭环后，
# 最后一手"烧成功了"靠人工盯串口——产线量级不可支撑。本脚本把"串口取 boot
# 报告 → 按判据打分"固化成命令：真板路径 `--port` 抓一段 UART 输出再走同一
# 打分单点；无板机器（CI）用 `--self-test` 验判据本体，判据词形与固件源码
# 逐条对表，固件改横幅/就绪行措辞时自检当场红。
#
# 判据词形真值源（N-32 单源）：rock3-contracts/deploy/image-manifest.toml [[target]] →
# rr3-codegen 生成 image-manifest-defaults_gen.toml 与固件 boot/markers_gen.rs；本脚本
# 常量由门 ⑬c（flash-legacy-check.sh）与契约逐字对表，改词形须同批改契约并重生成：
#   M_SURFACE      ← 横幅 1 行（boot/report.rs boot_banner）
#   M_CHIP_*       ← 芯片点名行（boot/report.rs）
#   READY periph-base … ← commands.rs 控制面就绪行
#   M_FAIL / M_HALT ← boot.rs fail-honest 臂（fail-closed 判红）
#
# 自检样本是词形 fixture（逐行注明源码出处），不是真板实录。真板首批回执
# （2026-12-12 DevKitC-1 S3）实证：控制面 READY 独占 UART2（commands.rs），
# console 抓取拓扑够不到——READY 判据按 surface 行 cmd= 拓扑裁定（独立面
# SKIP 注记，同口执法）；有线上板后的 READY 执法回执仍归 #28 敞口。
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

# 启动标记词形（与 rock3-contracts/deploy/image-manifest.toml 同源，门 ⑬c 对表）。
M_SURFACE='[periph] surface=esp-rs-std'
M_CHIP_ESP32='[periph] chip=esp32 '
M_CHIP_ESP32S3='[periph] chip=esp32s3 '
M_BOOT_READY='[periph] boot stage=ready'
M_FAIL='启动失败'
M_HALT='显式停机'

usage() {
  cat <<'EOF'
用法:
  bash rock3-tools/deploy/boot-verify.sh --score <报告文件> --chip esp32|esp32s3
  bash rock3-tools/deploy/boot-verify.sh --port <dev> [--seconds 15] --chip <chip>
  bash rock3-tools/deploy/boot-verify.sh --self-test
EOF
  exit "${1:-2}"
}

# 单项标记在场判分：命中打行并回 0，缺席打标点名并回 1（score_boot_report 共用）。
boot_mark_ok() {
  local line
  if line=$(grep -m1 -F "$2" "$1"); then
    echo "✓ $3: $line"
    return 0
  fi
  echo "✗ $4"
  return 1
}

# 打分单点（策略面唯一落点）：判据逐条点名，任一真红 rc=1。READY 按拓扑裁
# 定（真板首批回执实证，commands.rs 控制面独占 UART2）：surface 行 cmd=
# uart2@… 即命令面独立于日志口，console 抓取拓扑上够不到 READY——记 SKIP 并
# 点名复核路径，不计入判分；cmd 面与日志口同口（cmd=uart0）或 surface 缺席
# 时维持判红（fail-closed，不因裸板放宽有线上板的执法）。
score_boot_report() {
  local file="$1" want="$2" ok=0 total=4
  [ -f "$file" ] || { echo "ERROR: boot 报告不存在: $file" >&2; return 1; }
  local chip_mark
  case "$want" in
    esp32) chip_mark="$M_CHIP_ESP32" ;;
    esp32s3) chip_mark="$M_CHIP_ESP32S3" ;;
    *) echo "ERROR: 未知芯片档: ${want}（仅 esp32|esp32s3）" >&2; return 2 ;;
  esac
  echo "== boot 报告判分（#28）：report=$file chip=$want =="
  local cmdface
  if boot_mark_ok "$file" "$M_SURFACE" "boot 横幅在场" "boot 横幅缺席（${M_SURFACE}；固件 boot_banner 未打出）"; then
    ok=$((ok + 1))
  fi
  cmdface=$(grep -m1 '\[periph\] surface=' "$file" \
    | sed -n 's/.*[ ,;]cmd=\(uart[0-9]*\)@.*/\1/p' || true)
  if [ -n "$cmdface" ] && [ "$cmdface" != "uart0" ]; then
    echo "☆ READY periph-base SKIP：命令面 cmd=$cmdface 独立于日志口，console 抓取拓扑够不到（有线上板后以 HELP 探活复核，#28 敞口）"
  else
    # 执法臂：同口拓扑（或 surface 缺席，fail-closed）READY 计入判分。
    total=$((total + 1))
    if line=$(grep -m1 'READY periph-base' "$file"); then
      echo "✓ 控制面就绪行在场: $line"
      ok=$((ok + 1))
    else
      echo "✗ 控制面就绪行缺席（READY periph-base；命令面未起）"
    fi
  fi
  if boot_mark_ok "$file" "$chip_mark" "芯片点名与 --chip 一致" "芯片点名缺席或与 --chip=${want} 不符（烧错芯片固件即在此红）"; then
    ok=$((ok + 1))
  fi
  if boot_mark_ok "$file" "$M_BOOT_READY" "最终就绪行在场（全装配完成）" "最终就绪行缺席（${M_BOOT_READY}；启动中途 halt 或未完成装配）"; then
    ok=$((ok + 1))
  fi
  if grep -qF -e "$M_FAIL" -e "$M_HALT" "$file"; then
    grep -m2 -F -e "$M_FAIL" -e "$M_HALT" "$file" | sed 's/^/✗ 失败面行: /'
  else
    echo "✓ 失败面零命中（无 ${M_FAIL}/${M_HALT} 行）"
    ok=$((ok + 1))
  fi
  if [ "$ok" -eq "$total" ]; then
    echo "PASS  boot 自证 ${ok}/${total} 判据全过"
    return 0
  fi
  echo "FAIL  boot 自证 ${ok}/${total} 判据未过（rc=1）" >&2
  return 1
}

# 真板路径：先 espflash reset 复位，再经 console-log.py 抓 GRAB_SECONDS 秒
# UART 原始字节，走打分单点。独立运行（人工排查/产线复验）不在烧录链尾，
# boot 横幅须复位才能重打——复位由 espflash 的 DTR hard-reset 补上（espflash
# 与 flash-artifact 同一工具链约定，缺位 fail-closed）。抓取必须走
# console-log.py：raw 8N1 + 显式清 DTR/RTS（FLASHING.md §验收契约；裸
# cat/stty 打开 CH340 会把芯片按在复位/下载态），且不依赖 GNU timeout
# （macOS 无此命令）。复位在采集开流之前，避免双进程抢口互噬同步字节。
# 抓取失败/零字节 fail-closed。
grab_port_and_score() {
  [ -e "$port" ] || { echo "ERROR: 串口不存在: $port" >&2; exit 1; }
  command -v espflash >/dev/null 2>&1 || { echo "ERROR: espflash 未安装（复位依赖；cargo install espflash --locked）" >&2; exit 1; }
  command -v python3 >/dev/null 2>&1 || { echo "ERROR: python3 未安装（console-log.py 采集依赖）" >&2; exit 1; }
  local here grab err rc=0 why
  here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  grab="$(mktemp "${TMPDIR:-/tmp}/rr3-boot-report.XXXXXX")" \
    || { echo "ERROR: 建临时留档文件失败（TMPDIR 不可写？）" >&2; exit 1; }
  err="${grab}.err"
  echo "== 抓取 boot 报告：${port}（${GRAB_SECONDS}s，波特率随固件 console）=="
  espflash reset --port "$port" >/dev/null 2>&1 \
    || echo "WARN: espflash reset 未成功（板可能不在可连态），按原样继续抓取" >&2
  if ! python3 "$here/console-log.py" -p "$port" -b 115200 -s "$GRAB_SECONDS" \
      -o "$grab" >/dev/null 2>"$err"; then
    why=$(tail -n 2 "$err" 2>/dev/null | tr '\n' ' ')
    echo "ERROR: 串口抓取失败（${why:-console-log 无输出}；查占用/波特率/供电）" >&2
    rm -f "$grab" "$err"
    exit 1
  fi
  if [ ! -s "$grab" ]; then
    why=$(tail -n 2 "$err" 2>/dev/null | tr '\n' ' ')
    echo "ERROR: 抓取窗口内零字节（板未复位或波特率不符；${why:-无采集摘要}）" >&2
    rm -f "$grab" "$err"
    exit 1
  fi
  tail -n 2 "$err" 2>/dev/null | sed 's/^/  /' || true
  rm -f "$err"
  score_boot_report "$grab" "$chip" || rc=1
  echo "boot 报告留档: $grab"
  return "$rc"
}

# 自检六例（判据本体，CI 可跑）：fixture 行逐条出自固件生成词形——
#   surface/chip/失败面行 ← boot/markers_gen.rs（契约生成）+ boot.rs；READY 行 ← commands.rs；
#   运行面行 ← runtime.rs。例②⑥把 READY 拓扑裁定（cmd=uart2 SKIP / cmd=uart0 执法）
#   双向锁住，例⑤把"词形改须对表"从纪律升级为机制执法。
fixture_ok() {
  local cmd="${1:-uart2@230400}"
  cat <<EOF
${M_SURFACE} crate=esp32-periph-base oled=i2c0 servo=ledc rail=adc1 cmd=${cmd} line+frame planes=ctrl+runtime serial-servo n20-live
[periph] console=uart0@115200 secondary=none（读到本行即日志口正确）
${M_CHIP_ESP32}pins=classic
${M_BOOT_READY}
[periph] 运行面线程起（独占 I2C0 + LEDC；表情/舵机/扫描全在此面）
READY periph-base v0.4.0 ctrl/runtime split + serial-servo + baud230400 (type HELP for commands)
EOF
}

bv_case() { # <判过1|判红0> <报告文件> <chip> <通过文案> <未过文案>——score 断言单点（批1068 拆档：五例同构块收一机制，输入构造留在 self_test）
  local want=$1 f=$2 chip=$3 ok=$4 bad=$5 rc=0
  score_boot_report "$f" "$chip" >/dev/null 2>&1 || rc=$?
  if [ "$want" -eq 1 ] && [ "$rc" -ne 0 ]; then
    echo "FAIL  ${bad}" >&2
    return 1
  fi
  if [ "$want" -eq 0 ] && [ "$rc" -eq 0 ]; then
    echo "FAIL  ${bad}" >&2
    return 1
  fi
  echo "PASS  ${ok}"
}

self_test() {
  local tmp total=0
  tmp=$(mktemp)
  trap 'rm -rf "$tmp" "$tmp.neg1" "$tmp.neg2" "$tmp.neg3" "$tmp.neg4" "$tmp.pos2" "$tmp.port" "$tmp.shim"' RETURN

  fixture_ok >"$tmp"
  bv_case 1 "$tmp" esp32 \
    "① 正例（横幅+最终就绪+chip+失败面零命中；READY 因 cmd=uart2 拓扑 SKIP）判 PASS" \
    "自检①正例未过（uart2 拓扑 SKIP 侧误红）" && total=$((total + 1)) || return 1

  fixture_ok | grep -vF "$M_BOOT_READY" >"$tmp.neg4"
  bv_case 0 "$tmp.neg4" esp32 \
    "② 最终就绪行缺席判红（中途 halt/半启动不得放行）" \
    "自检②缺最终就绪行竞判 PASS（早停放行）" && total=$((total + 1)) || return 1

  fixture_ok uart0@115200 | grep -v 'READY periph-base' >"$tmp.neg1"
  bv_case 0 "$tmp.neg1" esp32 \
    "③ 同口拓扑（cmd=uart0）缺就绪行判红（READY 执法臂）" \
    "自检③同口拓扑缺 READY 竞判 PASS（就绪判据失明）" && total=$((total + 1)) || return 1

  fixture_ok uart0@115200 >"$tmp.pos2"
  bv_case 1 "$tmp.pos2" esp32 \
    "④ 同口拓扑（cmd=uart0）就绪行在场判 PASS 5/5" \
    "自检④同口拓扑 READY 在场竞判红（执法臂正例误伤）" && total=$((total + 1)) || return 1

  { fixture_ok; echo "[periph] ${M_FAIL}：oled_init"; } >"$tmp.neg2"
  bv_case 0 "$tmp.neg2" esp32 \
    "⑤ 含启动失败行判红（fail-honest 臂进判据）" \
    "自检⑤含启动失败行竞判 PASS（失败面失明）" && total=$((total + 1)) || return 1

  fixture_ok >"$tmp.neg3"
  bv_case 0 "$tmp.neg3" esp32s3 \
    "⑥ chip 失配判红（esp32 报告 vs --chip esp32s3）" \
    "自检⑥chip 失配竞判 PASS（烧错固件面失明）" && total=$((total + 1)) || return 1

  st_marker_case || return 1
  total=$((total + 1))

  st_grab_case "$tmp" || return 1
  total=$((total + 1))

  st_usage_case || return 1
  total=$((total + 1))

  echo "PASS  boot-verify 自检 ${total}/9 例全过"
}

# 判据词形与固件源码在场对拍（批932，批N 从 self_test 抽出守 50 行门）：头注释的
# "改词形须同批对表"从纪律升级为机制执法——固件改横幅/就绪/失败面措辞而本脚本
# 未跟时，源码 grep 缺席即红，不必等真板 --port 才发现判据失明。路径锚本脚本所在
# 叶（批950）：固件源码与本脚本同叶，git toplevel 随调用目录漂移（叶内跑会拼出
# 双路径，把锚定断裂误报成"词形漂移"——首拍实证）。
st_marker_case() {
  local fw w
  fw="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/firmware/esp32-periph-base/src"
  for w in "$M_SURFACE" "READY periph-base" "$M_CHIP_ESP32" "$M_CHIP_ESP32S3" \
    "$M_BOOT_READY" "$M_FAIL" "$M_HALT"; do
    grep -rqF "$w" "$fw/boot/markers_gen.rs" "$fw/boot.rs" "$fw/commands.rs" \
      || { echo "FAIL  自检⑥判据词形『${w}』在固件源码缺席（词形漂移，须同批对表）" >&2; return 1; }
  done
  echo "PASS  ⑥ 判据词形与固件源码在场对表（七词形全在场）"
  return 0
}

# 抓取失败可归因用例（S49-478）：用普通文件冒充串口（非 tty，termios 即拒）+
# PATH 垫片 espflash，无需真板；断言错误行带 console-log 的具体原因。
st_grab_case() {
  local tmp=$1 shim="$1.shim" gout grc=0
  mkdir -p "$shim"
  printf '#!/bin/sh\nexit 0\n' >"$shim/espflash"
  chmod +x "$shim/espflash"
  : >"$tmp.port"
  gout=$( (port="$tmp.port" GRAB_SECONDS=1 chip=esp32 \
    PATH="$shim:$PATH" grab_port_and_score) 2>&1 ) || grc=$?
  if [ "$grc" -ne 1 ] || ! grep -q '打开串口失败' <<<"$gout" \
    || ! grep -q '串口抓取失败' <<<"$gout"; then
    echo "FAIL  自检⑦抓取失败未带 console-log 具体原因（rc=${grc}；输出=${gout}）" >&2
    return 1
  fi
  echo "PASS  ⑦ 抓取失败带 console-log 具体原因（不再吞成通用一句）"
  return 0
}

# 选项缺值归因用例（S49-503）：--score 缺值须按用法错 rc=2 并点名，不得落 bash
# `${2:?}` 默认 rc=1 与 "bash: line N: 2: …" 噪声。
st_usage_case() {
  local self out rc=0
  self="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
  out=$(bash "$self" --score 2>&1) || rc=$?
  if [ "$rc" -ne 2 ] || ! grep -qF 'ERROR: --score 缺参数' <<<"$out" \
    || ! grep -qF '用法:' <<<"$out"; then
    echo "FAIL  自检⑧选项缺值未按用法错归因（rc=${rc}；输出=${out}）" >&2
    return 1
  fi
  echo "PASS  ⑧ 选项缺值按用法错 rc=2 归因（点名缺参数 + 用法）"
  rc=0
  out=$(bash "$self" --port /tmp/rr3-no-such-port --chip bogus 2>&1) || rc=$?
  if [ "$rc" -ne 2 ] || ! grep -qF '只支持' <<<"$out"; then
    echo "FAIL  自检⑧chip 非法未按用法错 rc=2 拒（rc=${rc}；输出=${out}）" >&2
    return 1
  fi
  echo "PASS  ⑧b --chip 非法按用法错 rc=2 点名（抓取前拒，不空耗窗口）"
  return 0
}

while [ $# -gt 0 ]; do
  case "$1" in
    --score | --port | --chip | --seconds)
      [ "$#" -ge 2 ] || { echo "ERROR: $1 缺参数" >&2; usage; }
      ;;
  esac
  case "$1" in
    --score) score_file="$2"; shift 2 ;;
    --port) port="$2"; shift 2 ;;
    --chip) chip="$2"; shift 2 ;;
    --seconds) GRAB_SECONDS="$2"; shift 2 ;;
    --self-test) selftest=1; shift ;;
    -h|--help) usage 0 ;;
    *) echo "ERROR: 未知参数 $1" >&2; usage ;;
  esac
done

if [ "$selftest" -eq 1 ]; then
  rc=0
  self_test || rc=$?
  exit "$rc"
fi
# chip 形制门（S49-524）：非法档原先拖到 score_boot_report 才拒——--port 路径先空耗
# 整个抓取窗口，且 rc=2 被 || rc=1 折成业务失败码；解析后立刻按用法错 rc=2 点名。
case "$chip" in
  '' | esp32 | esp32s3) ;;
  *) echo "ERROR: --chip 只支持 esp32|esp32s3: $chip" >&2; exit 2 ;;
esac
if [ -n "$port" ] && [ -n "$score_file" ]; then
  echo "ERROR: --port 与 --score 互斥（真板抓取与打分单点两用）" >&2
  exit 2
fi
if [ -n "$port" ]; then
  [ -n "$chip" ] || { echo "ERROR: --port 路径需 --chip" >&2; exit 2; }
  # 0 会让 console-log 的 -s 变成"直到 Ctrl-C"（抓取面挂死），非数字则退成 argparse 报错
  if ! [[ "$GRAB_SECONDS" =~ ^[0-9]+(\.[0-9]+)?$ ]] \
    || ! awk -v s="$GRAB_SECONDS" 'BEGIN { exit !(s > 0) }'; then
    echo "ERROR: --seconds 需正数（实得 ${GRAB_SECONDS}）" >&2
    exit 2
  fi
  grab_port_and_score
elif [ -n "$score_file" ]; then
  [ -n "$chip" ] || { echo "ERROR: --score 路径需 --chip" >&2; exit 2; }
  score_boot_report "$score_file" "$chip" || exit $?
else
  usage 2
fi
