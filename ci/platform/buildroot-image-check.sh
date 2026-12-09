#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Buildroot 出厂镜像内容只读断言（0.0.8 buildroot 轨）。genimage 成功不等于分区
# 内容对，本脚本把它变成可判的四组事实：
#   ① e2fsck 抓坏文件系统；② dumpe2fs 抓槽位标签漂移；③ debugfs 抓 rootfs 内容
#      （/usr/bin/rrd、S99rrd、/etc/fstab 四键、装配单 enabled_slots 列出的每个
#      模块的 manifest 与二进制、装载正门输入（装配单/契约册/平台事实表/接线档）与
#      运维入口——装配单声明什么，镜像就得有什么，缺任一模块 rrd 装载门判
#      assemble_broken 拒起）；④ fdtdump 抓 u-boot.itb 缺
#      BL31（binman 成功但 FIT 里没有 bl31 = "能烧不能启"）＋ idbloader 体量下限；
#   ⑤ inittab 抓串口登录面（M1"串口出 shell"的前件：缺 respawn getty 时镜像能启动
#      却没人能登录，板上只剩 blind 串口）；S99rrd 另过两级语法门（宿主 `sh -n` +
#      目标根 busybox `ash -n`——板上解释器不是宿主解释器，BusyBox ash 遇到语法错
#      整脚本拒跑，rrd 根本不启）；⑥ debugfs 抓出厂空分区不变量
#      （data/rr_staging 只许 lost+found——`empty = true` 漏写会把 rootpath 灌进去）；
#   ⑦ 双槽与恢复槽（`rr_b`/`rr_factory`）抓换槽后能否起（各带 rrd/S99rrd/装配单——
#      此前只验 `rr_a`，B 槽空则首次 OTA 切换即 brick）；⑧ mtools 回读 boot.vfat 的
#      extlinux.conf，抓 kernel/fdt 指向与 append 的 root/console 漂移（板上
#      Missing FDT / 无串口 / 挂错槽）；⑨ debugfs 抓 Mode 属主可执行位——入口与模块
#      二进制"在场但不可执行"时板上 spawn EACCES，在场断言看不见。
#
# 用法：bash rock3-tools/ci/platform/buildroot-image-check.sh [镜像目录] [宿主工具目录] [槽位清单]
#   缺省 /tmp/br-out/images 与 /tmp/br-out/host（buildroot job 的固定产出位）；
#   槽位清单由 `rr3-pack --print-slots` 产出（装配单 enabled_slots 唯一真值），
#   缺省 /tmp/rr3-slots.txt，缺席/为空即 br-slots 红（模块名单不许手抄）。
# 退出码：0 = 全过；1 = 任一组红（错误标题沿用 CI 注解面 br-fs/br-fsck/br-label/
#   br-empty/br-tool/br-rootfs/br-exec/br-mount/br-fstab/br-s99rrd/br-extlinux/br-fit/
#   br-tpl/br-getty/br-slots，取数面不变）。
set -euo pipefail

d="${1:-/tmp/br-out/images}"
host="${2:-/tmp/br-out/host}"
slots="${3:-/tmp/rr3-slots.txt}"

# 五个 ext4 分区：文件名 → 期望卷标（与 genimage.cfg / 分区布局文档同源）。
rr3_br_fsck() {
  local spec f want img got
  for spec in rr_a:rr_a rr_b:rr_b rr_factory:rr_factory rr_staging:rr_staging data:rr_data; do
    f="${spec%%:*}"
    want="${spec##*:}"
    img="${d}/${f}.ext4"
    if [ ! -s "$img" ]; then
      echo "::error title=br-fs::${f}.ext4 缺失"
      exit 1
    fi
    if ! "${host}/sbin/e2fsck" -fn "$img" >"/tmp/fsck-${f}.log" 2>&1; then
      echo "::error title=br-fsck::${f}.ext4 未过 e2fsck -fn"
      tail -8 "/tmp/fsck-${f}.log"
      exit 1
    fi
    got=$("${host}/sbin/dumpe2fs" -h "$img" 2>/dev/null | sed -n 's/^Filesystem volume name:[[:space:]]*//p')
    if [ "$got" != "$want" ]; then
      echo "::error title=br-label::${f}.ext4 标签 '$got' != '$want'（槽位标签漂移）"
      exit 1
    fi
    echo "PASS  ${f}.ext4 e2fsck + label=${got}"
  done
}

# 出厂空分区不变量（批352）：data / rr_staging 必须是**空文件系统**，根目录只允许
# lost+found。genimage 的 `empty = true` 一旦漏写/写错，会把整个 rootpath 灌进分区
#（genimage.cfg 注释与 patches/README 第 8 条记录的病形），而标签与 e2fsck 仍全绿。
rr3_br_empty_fs() {
  local f extra
  for f in data.ext4 rr_staging.ext4; do
    extra=$("${host}/sbin/debugfs" -R "ls -l /" "${d}/${f}" 2>/dev/null \
      | awk '$1 ~ /^[0-9]+$/ { n = $NF; if (n != "." && n != ".." && n != "lost+found") print }' \
      | head -5)
    if [ -n "$extra" ]; then
      echo "::error title=br-empty::${f} 出厂必须是空文件系统（除 lost+found 外不得有条目）"
      printf '%s\n' "$extra"
      exit 1
    fi
    echo "PASS  ${f} 出厂空分区（仅 lost+found）"
  done
}

# rootfs 内容：只查 fstab 不够——空文件系统也可能有标签；rrd 与 S99rrd 必须真在
# rr_a.ext4 里，才证明 srcpath 生效。
rr3_br_rootfs() {
  local p
  if [ ! -x "${host}/sbin/debugfs" ]; then
    echo "::error title=br-tool::host debugfs 缺席（host-e2fsprogs 未装 debugfs）"
    exit 1
  fi
  for p in /usr/bin/rrd /etc/init.d/S99rrd; do
    rr3_br_need rr_a.ext4 "$p" "rootfs 未装入"
    rr3_br_exec rr_a.ext4 "$p"
  done
}

# 单件在场判据（debugfs stat 看 Inode）：镜像名 / 路径 / 调用方给的缺件语境。
rr3_br_need() {
  if ! "${host}/sbin/debugfs" -R "stat $2" "${d}/$1" 2>&1 | grep -q 'Inode:'; then
    echo "::error title=br-rootfs::$1 缺 $2（$3）"
    exit 1
  fi
  echo "PASS  $1 含 $2"
}

# 可执行位判据（批358）：在场不等于能跑——`install` 掉 `-m`、或 `fs::copy` 丢了位，
# 板上 rrd / 模块 spawn 直接 EACCES，而"文件在场"断言仍绿。debugfs stat 的
# `Mode: 0755` 是权限三位（不含文件类型），属主可执行位不在即红。
rr3_br_exec() {
  local mode perm
  mode=$("${host}/sbin/debugfs" -R "stat $2" "${d}/$1" 2>/dev/null \
    | sed -n 's/.*Mode:[[:space:]]*\([0-7][0-7]*\).*/\1/p' | head -1)
  if [ -z "$mode" ]; then
    echo "::error title=br-exec::$1 读不到 $2 的 Mode（在场断言已过但 stat 无 Mode 行）"
    exit 1
  fi
  perm="${mode: -3}"
  if (( (0${perm} & 0100) == 0 )); then
    echo "::error title=br-exec::$1 的 $2 缺属主可执行位（Mode=${mode}，板上 spawn EACCES）"
    exit 1
  fi
  echo "PASS  $2 可执行（Mode=${mode}）"
}

# 装配覆盖（批350/356）：模块名单唯一真值 = 装配单 enabled_slots（`rr3-pack
# --print-slots` 产出，注入循环与本断言同吃一份）。清单缺席/为空即红——空清单会
# 让断言零模块通过，正是"机制打空"的假绿。逐模块查 manifest + 二进制（二进制名
# 与模块名同形是仓内生成器约定，entry 装机改写见 rr3-pack）。
rr3_br_modules() {
  local m p
  if [ ! -s "${slots}" ]; then
    echo "::error title=br-slots::槽位清单 ${slots} 缺席或为空（装配单是模块名单唯一真值）"
    exit 1
  fi
  while IFS= read -r m; do
    [ -n "$m" ] || continue
    for p in module.toml "$m"; do
      rr3_br_need rr_a.ext4 "/usr/lib/rockrobot3/modules/$m/$p" "装配缺模块"
    done
    rr3_br_exec rr_a.ext4 "/usr/lib/rockrobot3/modules/$m/$m"
    echo "PASS  模块 ${m}（manifest + binary 在场且可执行）"
  done <"${slots}"
}

# 装载正门输入与运维入口（批350）：S99rrd 的 --profile/--contracts 各有落点，缺席
# 即开机拒起；rr3-ctl / rr3-ota-ctl 是运维面入口，镜像缺件只在现场才发现。
# 成员清单对齐 rrd 装载真值集（profile/契约册/平台事实表/接线档）：本轨是 RK3566
# 参考机（distro 档 chip=rk3566），换机型档时这四类路径随装配单改，不在此盲猜。
rr3_br_install() {
  local p
  for p in /usr/lib/rockrobot3/profiles/variants/distro.toml \
    /usr/lib/rockrobot3/contracts/messaging/topics.toml \
    /usr/lib/rockrobot3/hardware/soc/rk3566.toml \
    /usr/lib/rockrobot3/hardware/machines/distro.toml; do
    rr3_br_need rr_a.ext4 "$p" "装配缺安装位"
  done
  for p in /usr/bin/rr3-ctl /usr/bin/rr3-ota-ctl /usr/bin/rrd-supervise; do
    rr3_br_need rr_a.ext4 "$p" "装配缺运维入口/守护壳"
    rr3_br_exec rr_a.ext4 "$p"
  done
  echo "PASS  装载正门输入（装配单/契约/平台表/接线档）与运维入口齐套且可执行"
}

# 双槽与出厂恢复槽（批353）：rr_b 是 OTA 对侧槽、rr_factory 是恢复镜像，三者同
# srcpath 但此前只验 rr_a——B 槽缺 rrd 时首次 OTA 切换即 brick，恢复槽空则兜底
# 失效。判据取"换槽后必须能起"的最小集：rrd、S99rrd、装配单。
rr3_br_slots() {
  local img p
  for img in rr_b.ext4 rr_factory.ext4; do
    for p in /usr/bin/rrd /etc/init.d/S99rrd; do
      rr3_br_need "$img" "$p" "对侧/恢复槽未装入（切换或恢复会 brick）"
      rr3_br_exec "$img" "$p"
    done
    rr3_br_need "$img" /usr/lib/rockrobot3/profiles/variants/distro.toml "对侧/恢复槽缺装配单"
    echo "PASS  ${img} 含 rrd/S99rrd/装配单（可执行，与 rr_a 同源）"
  done
}

# 挂载面（批343/348）：fstab 三键 + /dev 不重复挂载 + tmpfs 挂载点目录在场。
rr3_br_fstab() {
  local k p fstab
  # 同批360 根因：内容型取数只收 stdout——debugfs 版本横幅走 stderr，并进内容后
  # 既污染人读诊断，也让按行判据（^devtmpfs…）面对横幅行。
  fstab=$("${host}/sbin/debugfs" -R "cat /etc/fstab" "${d}/rr_a.ext4" 2>/dev/null || true)
  for k in sysfs "LABEL=rr_data" "LABEL=rr_staging"; do
    if ! printf '%s\n' "$fstab" | grep -q "$k"; then
      echo "::error title=br-fstab::rr_a.ext4 的 /etc/fstab 缺 '$k'"
      printf '%s\n' "$fstab"
      exit 1
    fi
  done
  echo "PASS  rr_a.ext4 /etc/fstab 含 sysfs/rr_data/rr_staging"
  # /dev 不得再写 devtmpfs 行（批348）：内核已按 CONFIG_DEVTMPFS_MOUNT=y 自动挂载，
  # 重复挂载每次启动多一条 "already mounted" 错误行；该前件由 kernel.fragment 显式
  # 钉住、构建期 .config 断言复核（buildroot.yml）。
  if printf '%s\n' "$fstab" | grep -qE '^devtmpfs[[:space:]]+/dev[[:space:]]'; then
    echo "::error title=br-fstab::/etc/fstab 仍写 devtmpfs /dev（内核已自动挂载，重复挂载会报错）"
    exit 1
  fi
  echo "PASS  /etc/fstab 不重复挂载 /dev（内核 devtmpfs 自动挂载）"
  # tmpfs 挂载点必须在根里先存在（批343）：mount -a 不建目录，缺 /var/run 时
  # rrd 的 pid 文件与 UDS bind 全失败，镜像"能启动但守护起不来"。
  for p in /var/run /var/log; do
    if ! "${host}/sbin/debugfs" -R "stat ${p}" "${d}/rr_a.ext4" 2>&1 | grep -q 'Inode:'; then
      echo "::error title=br-mount::rr_a.ext4 缺 tmpfs 挂载点 ${p}（mount -a 会失败）"
      exit 1
    fi
    echo "PASS  tmpfs 挂载点 ${p} 在场"
  done
}

# S99rrd 两件（批340/341）：装载正门参数同形 + 启动失败点名。
rr3_br_s99() {
  local k s99 tmp_s99
  # 装载正门参数（批340）：S99rrd 必须与 rrd.service 的 ExecStart 同形传 --contracts
  # 与 --profile。历史上这里只传 --socket/--manifest，装载门十位判据一位不跑而 rrd
  # 退出 0（status 敞口 20 的病形）——参数漂移必须由镜像断言拦下。
  # 只取 stdout：debugfs 把版本横幅打到 stderr（实测 "debugfs 1.4x.x …"），
  # 与内容合并后 `sh -n` 会把横幅当第一条语句判红——语法门的输入必须是纯文件内容。
  s99=$("${host}/sbin/debugfs" -R "cat /etc/init.d/S99rrd" "${d}/rr_a.ext4" 2>/dev/null || true)
  for k in "--contracts" "--profile"; do
    if ! printf '%s\n' "$s99" | grep -q -- "$k"; then
      echo "::error title=br-s99rrd::/etc/init.d/S99rrd 缺 ${k}（装载门不跑却会绿）"
      exit 1
    fi
  done
  echo "PASS  S99rrd 传 --contracts 与 --profile（装载正门同形）"
  # 启动失败点名（批341）：-b 后台化后 rrd 的 stderr 不落串口，装载门拒起时若连
  # 点名都没有，现场只剩"没有模块、没有原因"。脚本里必须有这条诊断与手工复现命令。
  if ! printf '%s\n' "$s99" | grep -q 'S99rrd: rrd 未存活'; then
    echo "::error title=br-s99rrd::S99rrd 缺启动失败点名（装载门拒起时启动面静默）"
    exit 1
  fi
  echo "PASS  S99rrd 含启动失败点名与手工复现命令"
  # 守护壳接线（批469）：S99rrd 必须经 rrd-supervise 起 rrd，且自检按子进程 pid
  # 判活——壳会持续重试，"壳活着"不等于"rrd 活着"（旧自检读 /var/run/rrd.pid）。
  for k in "/usr/bin/rrd-supervise" "rrd-child.pid" "已有守护壳" "孤儿 rrd" "rrd-console.log"; do
    if ! printf '%s\n' "$s99" | grep -q -- "$k"; then
      echo "::error title=br-s99rrd::S99rrd 缺 ${k}（崩溃后无人重启或自检判错对象）"
      exit 1
    fi
  done
  echo "PASS  S99rrd 经 rrd-supervise 起 rrd，自检读子进程 pid"
  # 语法门（批360/批364）：字符串断言看不见语法错——板上 BusyBox ash 遇到语法错会
  # 整脚本拒跑，rrd 根本不启，而"含某字符串"仍全绿。先宿主 `sh -n` 判 POSIX 大致面，
  # 再交目标根 BusyBox ash 复判（宿主解释器不是目标解释器，语法子集不同）。
  tmp_s99=$(mktemp "${TMPDIR:-/tmp}/rr3-s99.XXXXXX")
  printf '%s\n' "$s99" >"$tmp_s99"
  if ! sh -n "$tmp_s99" 2>/tmp/rr3-s99-syntax.log; then
    echo "::error title=br-s99rrd::/etc/init.d/S99rrd 语法不过 sh -n（BusyBox ash 启动即拒）"
    head -5 /tmp/rr3-s99-syntax.log
    rm -f "$tmp_s99"
    exit 1
  fi
  echo "PASS  S99rrd 过宿主 sh -n（POSIX 语法）"
  rr3_br_s99_ash "$tmp_s99"
  rm -f "$tmp_s99"
}

# 目标解释器语法门（批364）：真正解释 S99rrd 的是板上 BusyBox ash，不是宿主 sh。
# 判据 = 用镜像同源目标根的 busybox 在 qemu-aarch64 下 `ash -n`；qemu/busybox 缺位
# 即红（不吃"跳过"当通过——那会把解释器差异留在真板首启）。
rr3_br_s99_ash() {
  local target bb label="${2:-S99rrd}"
  target="$(cd "${d}/.." && pwd)/target"
  bb="${target}/bin/busybox"
  if ! command -v qemu-aarch64-static >/dev/null 2>&1; then
    echo "::error title=br-tool::qemu-aarch64-static 缺席（目标 busybox 语法门无法执行）"
    exit 1
  fi
  if [ ! -x "$bb" ]; then
    echo "::error title=br-tool::目标根缺 ${bb}（无法用板上解释器判 ${label}）"
    exit 1
  fi
  if ! qemu-aarch64-static -L "$target" "$bb" ash -n "$1" 2>/tmp/rr3-s99-ash.log; then
    echo "::error title=br-s99rrd::${label} 不过目标 BusyBox ash -n（板上 ash 启动即拒）"
    head -5 /tmp/rr3-s99-ash.log
    exit 1
  fi
  echo "PASS  ${label} 过目标 BusyBox ash -n（与板上同解释器）"
}

# 守护壳（批469）：与 S99rrd 同三道判据（在场/语法/目标解释器），外加宿主自检
# ——壳的重启—退出策略是行为面，字符串断言看不见"失败后不重启/正常退出仍重启"。
rr3_br_supervise() {
  local sv tmp_sv
  sv=$("${host}/sbin/debugfs" -R "cat /usr/bin/rrd-supervise" "${d}/rr_a.ext4" 2>/dev/null || true)
  if [ -z "$sv" ]; then
    echo "::error title=br-supervise::rootfs 缺 /usr/bin/rrd-supervise（崩溃后 rrd 不回来）"
    exit 1
  fi
  tmp_sv=$(mktemp "${TMPDIR:-/tmp}/rr3-sv.XXXXXX")
  printf '%s\n' "$sv" >"$tmp_sv"
  if ! sh -n "$tmp_sv" 2>/tmp/rr3-sv-syntax.log; then
    echo "::error title=br-supervise::rrd-supervise 语法不过 sh -n"
    head -5 /tmp/rr3-sv-syntax.log
    rm -f "$tmp_sv"
    exit 1
  fi
  rr3_br_s99_ash "$tmp_sv" rrd-supervise
  if ! sh "$tmp_sv" --self-test >/tmp/rr3-sv-selftest.log 2>&1; then
    echo "::error title=br-supervise::rrd-supervise 宿主自检失败（重启/退出策略漂移）"
    # 逐行压注解：job 日志要鉴权，自检输出是唯一匿名可读的归因面（批475）。
    while IFS= read -r line; do
      [ -n "$line" ] && printf '::error title=br-supervise-selftest::%s\n' "${line:0:900}"
    done < <(head -8 /tmp/rr3-sv-selftest.log)
    rm -f "$tmp_sv"
    exit 1
  fi
  sed -n 's/^PASS  /PASS  /p' /tmp/rr3-sv-selftest.log
  rm -f "$tmp_sv"
}

# 引导面（批354）：boot.vfat 里的 extlinux.conf 是 U-Boot distro boot 的唯一入口，
# kernel/fdt 行必须指向分区内真实存在的文件、append 行必须保住串口控制台与 A 槽
# 根标签——任一处漂移只在板上现形（Missing FDT / 无串口 / 挂错槽），而镜像断言
# 此前只看 GPT 与 images 目录。取数用 Buildroot 选入的 host-mtools。
# 批355 实测：vfat 的 files 列表会把带路径的源按 basename 摊到根，boot.vfat 里
# 只有 /extlinux.conf 而没有 /extlinux/extlinux.conf——genimage.cfg 已改 file 段。
rr3_br_extlinux() {
  local conf opt rel line root
  if [ ! -x "${host}/bin/mtype" ]; then
    echo "::error title=br-tool::host mtools 缺席（mtype 不可用，boot.vfat 无法回读）"
    exit 1
  fi
  # MTOOLS_SKIP_CHECK=1 与 genimage 同口径：裸文件系统镜像的几何告警不许变成读取失败。
  conf=$(MTOOLS_SKIP_CHECK=1 "${host}/bin/mtype" -i "${d}/boot.vfat" \
    ::/extlinux/extlinux.conf 2>/dev/null || true)
  if [ -z "$conf" ]; then
    echo "::error title=br-extlinux::boot.vfat 缺 /extlinux/extlinux.conf（U-Boot distro boot 只扫该路径）"
    # 自诊断（批355）：把分区根列出来——若是 files 列表把路径摊平，这里会看到
    # 根级 extlinux.conf，一眼定位"文件在但路径错"与"文件真缺"两种病形。
    root=$(MTOOLS_SKIP_CHECK=1 "${host}/bin/mdir" -i "${d}/boot.vfat" ::/ 2>&1 | head -6 || true)
    printf '%s\n' "$root"
    echo "::error title=br-extlinux-root::boot.vfat 根目录：$(printf '%s' "$root" | tr '\n' '|' | cut -c1-600)"
    exit 1
  fi
  for opt in kernel fdt; do
    line=$(printf '%s\n' "$conf" | sed -n "s/^[[:space:]]*${opt}[[:space:]][[:space:]]*//p" | head -1)
    rel="${line#/}"
    if [ -z "$rel" ]; then
      echo "::error title=br-extlinux::extlinux.conf 缺 ${opt} 行"
      exit 1
    fi
    if ! MTOOLS_SKIP_CHECK=1 "${host}/bin/mtype" -i "${d}/boot.vfat" "::/${rel}" >/dev/null 2>&1; then
      echo "::error title=br-extlinux::extlinux.conf 的 ${opt} 指向 /${rel}，boot.vfat 内不存在（板上 Missing FDT/kernel）"
      exit 1
    fi
    echo "PASS  extlinux ${opt} /${rel} 在 boot.vfat 内"
  done
  line=$(printf '%s\n' "$conf" | sed -n 's/^[[:space:]]*append[[:space:]][[:space:]]*//p' | head -1)
  for opt in "root=LABEL=rr_a" "console=ttyS2"; do
    if ! printf '%s\n' "$line" | grep -q -- "$opt"; then
      echo "::error title=br-extlinux::extlinux.conf 的 append 缺 ${opt}（挂错槽或无串口控制台）"
      exit 1
    fi
  done
  echo "PASS  extlinux append 含 root=LABEL=rr_a 与 console=ttyS2"
}

# FIT 与 TPL：u-boot.itb 缺 atf-bl31 = 能烧不能启；idbloader 体量下限抓缺 TPL。
rr3_br_fit() {
  local sz
  if ! "${host}/bin/fdtdump" "${d}/u-boot.itb" 2>/dev/null | grep -q 'atf-bl31'; then
    echo "::error title=br-fit::u-boot.itb 缺 atf-bl31（BL31 未进 FIT）"
    exit 1
  fi
  echo "PASS  u-boot.itb 含 atf-bl31"
  sz=$(stat -c%s "${d}/idbloader.img")
  if [ "$sz" -lt 100000 ]; then
    echo "::error title=br-tpl::idbloader.img 仅 ${sz} B，疑似缺 TPL"
    exit 1
  fi
  echo "PASS  idbloader.img ${sz} B（含 TPL/SPL）"
}

# 串口登录面：Buildroot 缺省 getty 落 console（BR2_TARGET_GENERIC_GETTY 默认 y、
# port=console），console 即 extlinux cmdline 的 ttyS2。缺这条时镜像能启动、串口却
# 没有登录 prompt——M1 的"串口出 shell"就无从谈起（板上只剩 blind 串口）。
rr3_br_getty() {
  local initab line
  # 内容型取数只收 stdout（批360 根因）：debugfs 横幅走 stderr，并入后污染诊断输出。
  initab=$("${host}/sbin/debugfs" -R "cat /etc/inittab" "${d}/rr_a.ext4" 2>/dev/null || true)
  line=$(printf '%s\n' "$initab" | grep -E '^[^#].*:respawn:/sbin/getty' | head -1)
  if [ -z "$line" ]; then
    echo "::error title=br-getty::rr_a.ext4 的 /etc/inittab 无 respawn getty（串口无登录面）"
    printf '%s\n' "$initab"
    exit 1
  fi
  echo "PASS  inittab getty: ${line}"
}

rr3_br_fsck
rr3_br_empty_fs
rr3_br_rootfs
rr3_br_modules
rr3_br_install
rr3_br_slots
rr3_br_fstab
rr3_br_s99
rr3_br_supervise
rr3_br_extlinux
rr3_br_getty
rr3_br_fit
