#!/usr/bin/env bash
# legacy-map: 新入口见 rock3-contracts/deploy/legacy-flash-map.toml（rr3-flash）
# SPDX-License-Identifier: Apache-2.0
# flash-artifact —— 烧录 CI 制品（ELF），**不构建**（W7-b4 起：本地资源有限，
# 固件一律来自流水线制品；本脚本只做校验 + espflash）。
#
# 为什么必须显式带分区表（N-33）：分区表按芯片由装配单经 rr3-codegen 生成——
# classic 4MB 表 = factory（无 spool）；S3 16MB 表 = factory + ota_0 + ota_1 +
# spool。espflash 从当前目录猜表会把内置默认表烧上去。本脚本按 --chip 钉到
# 工程内真值并在烧录前校验标签（缺/多即拒烧，fail-closed）。
#
# 为什么建议显式带 bootloader：ELF 只含 app，不含引导镜像；espflash 不给
# --bootloader 时用其自带镜像（IDF 版本与 app 不保证一致）。发布包随带与 app
# 同版 bootloader 时用 --bootloader 指过去；未带时 PASS 行如实打印"内置"。
set -euo pipefail
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；ELF ${elf:-未定}）" >&2' ERR

usage() {
  cat <<'EOF'
用法:
  bash rock3-tools/deploy/flash-artifact.sh <elf> [--chip esp32|esp32s3]
                                       [--bootloader <bin>] [--port <dev>] [--monitor]
                                       [--verify] [--check-only]
例:
  bash rock3-tools/deploy/flash-artifact.sh ./rr3-periph-base-esp32-safe-dev.elf \
    --bootloader ./rr3-bootloader-esp32-dev.bin --monitor
说明:
  --verify   烧录后自动抓串口 boot 报告并按判据打分（#28；需 --port），
             替代人工盯串口——判据见 boot-verify.sh。与 --monitor 互斥。
  --check-only  只跑 ① 输入校验（制品/分区表/bootloader/工具链）即止，不触串口：
             无板机器的预检面，也让流水线能验这条上板入口（批1184）。
EOF
  exit "${1:-2}"
}

st_shim() { # <临时根>：垫片 espflash（--version 4.x；reset 过；flash 记 argv 并复制末参）
  local bin="$1/bin"
  mkdir -p "$bin"
  cat >"$bin/espflash" <<'EOF'
#!/usr/bin/env bash
if [ "${1:-}" = "--version" ]; then echo "espflash 4.0.0"; exit 0; fi
[ "${1:-}" = "reset" ] && exit 0
printf '%s\n' "$@" >"$RR3_ST/argv"
last="${!#}"
cp -- "$last" "$RR3_ST/seen"
EOF
  chmod +x "$bin/espflash"
}

st_neg() { # <临时根>：固件目录缺位归因 + --verify 失败归因（不得落"意外退出"噪声）
  local t="$1" rc=0 out
  mkdir -p "$t/tree/deploy"
  cp "$0" "$t/tree/deploy/flash-artifact.sh"
  if out=$(bash "$t/tree/deploy/flash-artifact.sh" "$t/elf.bin" --check-only 2>&1); then
    echo "FAIL  self-test：固件目录缺位仍放行" >&2
    return 1
  else
    rc=$?
  fi
  if [ "$rc" -ne 1 ] || ! grep -q '固件目录缺位' <<<"$out"; then
    printf 'FAIL  self-test：固件目录缺位未点名（rc=%s；输出=%s）\n' "$rc" "$out" >&2
    return 1
  fi
  : >"$t/port"
  rc=0
  out=$(RR3_ST="$t" PATH="$t/bin:$PATH" bash "$0" "$t/elf.bin" --chip esp32 \
    --port "$t/port" --verify 2>&1) || rc=$?
  if [ "$rc" -ne 1 ] || ! grep -q 'boot 自证未过' <<<"$out" || grep -q '意外退出' <<<"$out"; then
    printf 'FAIL  self-test：--verify 失败归因不清（rc=%s；输出=%s）\n' "$rc" "${out:0:300}" >&2
    return 1
  fi
  rc=0
  out=$(bash "$0" "$t/elf.bin" --chip 2>&1) || rc=$?
  if [ "$rc" -ne 2 ] || ! grep -qF 'ERROR: --chip 缺参数' <<<"$out" \
    || grep -q '意外退出' <<<"$out"; then
    printf 'FAIL  self-test：选项缺值未按用法错归因（rc=%s；输出=%s）\n' "$rc" "${out:0:200}" >&2
    return 1
  fi
  echo "PASS  self-test：固件目录缺位/--verify 失败/选项缺值均点名归因（无'意外退出'噪声）"
  return 0
}

self_test() {
  local t last rc out
  t="$(mktemp -d "${TMPDIR:-/tmp}/rr3-flash-st.XXXXXX")"
  trap '[ -n "${t:-}" ] && rm -rf "$t"' EXIT
  st_shim "$t"
  printf '\177ELF\002\001\001\000' >"$t/elf.bin"
  printf '\351\000\000\000' >"$t/boot.bin"
  RR3_ST="$t" PATH="$t/bin:$PATH" bash "$0" "$t/elf.bin" --chip esp32 \
    --bootloader "$t/boot.bin" >/dev/null || {
    echo "FAIL  self-test：正例烧录失败" >&2
    return 1
  }
  last="$(tail -n 1 "$t/argv")"
  if [ "$last" = "$t/elf.bin" ]; then
    echo "FAIL  self-test：espflash 收到的是原路径（校验与烧录不同源）" >&2
    return 1
  fi
  cmp -s "$t/seen" "$t/elf.bin" || {
    echo "FAIL  self-test：烧录件与校验件字节不符" >&2
    return 1
  }
  echo "PASS  self-test：烧录走校验过的私有副本（同源），清理后无残留"
  st_neg "$t" || return 1
  rc=0
  out=$(bash "$0" "$t/elf.bin" --help 2>&1) || rc=$?
  if [ "$rc" -ne 0 ] || ! grep -qF '用法:' <<<"$out"; then
    echo "FAIL  self-test：ELF 后 --help 应 rc=0 并打用法（实得 rc=${rc}）" >&2
    return 1
  fi
  echo "PASS  self-test：--help 任意位置 rc=0 打用法（旧写法 ELF 后落 usage 退出 2）"
  return 0
}

[ $# -ge 1 ] || usage
case "$1" in
  -h|--help) usage 0 ;;
  --self-test) self_test; exit $? ;;
esac
elf="$1"
shift
chip="esp32"
boot=""
port=""
monitor=0
verify=0
check_only=0
while [ $# -gt 0 ]; do
  case "$1" in
    --chip | --bootloader | --port)
      [ "$#" -ge 2 ] || { echo "ERROR: $1 缺参数" >&2; usage; }
      ;;
  esac
  case "$1" in
    --chip) chip="$2"; shift 2 ;;
    --bootloader) boot="$2"; shift 2 ;;
    --port) port="$2"; shift 2 ;;
    --monitor) monitor=1; shift ;;
    --verify) verify=1; shift ;;
    --check-only) check_only=1; shift ;;
    -h|--help) usage 0 ;;
    *) echo "ERROR: 未知参数 $1" >&2; usage ;;
  esac
done
if [ "$monitor" = 1 ] && [ "$verify" = 1 ]; then
  echo "ERROR: --monitor 与 --verify 互斥（人工盯串口与自动判分两用）" >&2
  exit 2
fi
if [ "$verify" = 1 ] && [ -z "$port" ]; then
  echo "ERROR: --verify 需 --port（自动判分走串口抓取）" >&2
  exit 2
fi
# 输入面先判（批1184）：参数错与工具链缺是两种归因，不该被工具链检查抢先掩盖。
case "$chip" in esp32|esp32s3) ;; *) echo "ERROR: --chip 只支持 esp32/esp32s3: $chip" >&2; exit 2 ;; esac

# 分区表与判分件与本脚本同叶（批950）：路径锚脚本自身而非 git toplevel——
# toplevel 随调用目录漂移（伞仓根 vs 叶根），脚本相对锚两种上下文同解。
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
die() { echo "ERROR: $*" >&2; exit 1; }
# 打印面用规范化路径（`deploy/../firmware` 这种形状在板侧日志里看着像另一个目录）。
# 固件目录缺位（部分检出）在 cd 处点名归因（S49-485），不落"意外退出：cd"。
fw_dir="$(cd "$here/../firmware/esp32-periph-base" 2>/dev/null && pwd)" \
  || die "固件目录缺位（分区表真值所在）: $here/../firmware/esp32-periph-base"
case "$chip" in
  esp32) csv_name=partitions_classic.csv ;;
  *) csv_name=partitions_s3.csv ;;
esac
csv="$fw_dir/${csv_name}"

echo "== ① 输入校验（制品 + 工具链，不构建）=="
[ -f "$elf" ] || die "ELF 不存在: ${elf}（先下载 release 资产或 Actions 固件制品）"
[ -f "$csv" ] || die "分区表缺位: $csv"
if [ -n "$boot" ]; then
  [ -f "$boot" ] || die "bootloader 不存在: $boot"
fi
stage=""
cleanup() { [ -n "$stage" ] && rm -rf "$stage"; }
trap cleanup EXIT
stage="$(mktemp -d "${TMPDIR:-/tmp}/rr3-flash-art.XXXXXX")"
cp -- "$elf" "$stage/elf.bin" || die "ELF 复制失败: $elf"
cp -- "$csv" "$stage/partitions.csv" || die "分区表复制失败: $csv"
elf_chk="$stage/elf.bin"
csv_chk="$stage/partitions.csv"
[ "$(head -c 4 "$elf_chk" | od -An -tx1 | tr -d ' \n')" = "7f454c46" ] || die "不是 ELF: $elf"
if [ "$chip" = esp32 ]; then
  grep -Eq '^[[:space:]]*factory,' "$csv_chk" || die "分区表无 factory 条目: $csv"
  if grep -Eq '^[[:space:]]*spool,' "$csv_chk"; then
    die "classic 分区表含 spool（classic safe 无云承载）: $csv"
  fi
else
  for need in factory ota_0 ota_1 spool; do
    grep -Eq "^[[:space:]]*${need}," "$csv_chk" || die "S3 分区表无 ${need} 条目: ${csv}"
  done
fi
boot_desc="espflash 内置"
boot_chk=""
if [ -n "$boot" ]; then
  cp -- "$boot" "$stage/bootloader.bin" || die "bootloader 复制失败: $boot"
  boot_chk="$stage/bootloader.bin"
  [ "$(head -c 1 "$boot_chk" | od -An -tx1 | tr -d ' \n')" = "e9" ] \
    || die "不是 ESP 引导镜像（首字节应为 e9）: $boot"
  boot_desc="$boot"
fi
command -v espflash >/dev/null 2>&1 || die "espflash 未安装（cargo install espflash --locked）"
esp_v="$(espflash --version)" || die "espflash 版本读取失败"
case "$esp_v" in espflash\ 4.*) ;; *) die "espflash 非 4.x: $esp_v" ;; esac
echo "PASS  ELF=$elf chip=$chip bootloader=$boot_desc partition-table=$csv"
if [ "$check_only" = 1 ]; then
  echo "PASS  check-only：输入校验全过，未触串口（espflash 未调用）"
  exit 0
fi

echo "== ② 烧录（espflash，bootloader/分区表/应用一次写入；NVS 保留）=="
args=(flash --chip "$chip" --partition-table "$csv_chk")
[ -n "$boot" ] && args+=(--bootloader "$boot_chk")
[ -n "$port" ] && args+=(--port "$port")
[ "$monitor" = 1 ] && args+=(--monitor)
espflash "${args[@]}" "$elf_chk" || die "espflash 烧录失败（查串口占用/供电/波特率）"
echo "PASS  烧录完成；看门狗/monitor 输出以 [spool]/[mic]/[mem] 行取证"

if [ "$verify" = 1 ]; then
  echo "== ③ boot 自证（#28：串口抓取 + 判据打分，替代人工盯串口）=="
  bash "$here/boot-verify.sh" --port "$port" --chip "$chip" \
    || { rc=$?; echo "FAIL  boot 自证未过（rc=${rc}；判据与抓取原因见上）" >&2; exit "$rc"; }
fi
