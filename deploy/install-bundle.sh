#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 版本化部署包的原子安装 / 失败回滚（A10.2）。
#
# 用法：sudo bash rock3-tools/deploy/install-bundle.sh [--check-only] <bundle.tar.gz> [安装根]
#   安装根缺省 /usr/lib/rockrobot3，二进制位缺省 /usr/bin（RR3_INSTALL_BIN 覆盖）。
#   --check-only：只跑预检（A10 结构 / 必需件 / 模块二进制 / unit 的 profile 对齐）
#   即止，**不停 rrd、不动装机树**——产线与现场先验下载件，再决定是否换树（批1186）。
#
# 为什么不是"解包覆盖"：2026-11-08 真板实录是 HEAD rrd + 旧 profile/旧模块的
# 半更新态（装载拒启 + 描述符键不认 → 模块崩溃循环）。本脚本把"整树换位"
# 做成一次 rename：同文件系统内 old→prev、stage→root 两步，窗口只在 rrd 停机
# 期间；任何一步失败都按同一路径回退，不留下半套装机树。
#
# 保留非本包内容：装机树里的 rr3-brain 等未进包的模块以现树为底叠加（stage
# 先整树复制再解包覆盖），换树不会把未打包模块连带删掉。
#
# 并发面（批1199/1211）：整树换位与二进制替换必须独占——同一台机器上两个安装并发跑会
# 留下"新树 + 旧二进制"的哑机。锁住 /run/rockrobot3-install.lock（RR3_INSTALL_LOCK
# 可覆盖），拿不到即在动 rrd 之前拒；--check-only 同样取锁：换树窗口内的树是瞬间态，
# 此时预检的结论无意义，直接点名"安装正在进行"。
set -euo pipefail

# 旗标与位置参数分开解析：`--check-only` 可在任意位置，其余按出现顺序落 BUNDLE/ROOT。
# 用法面形制门（S49-510）：手误选项/多余位置参数按用法错 rc=2 点名，不落「部署包不存在」。
usage_die() { echo "FAIL  $1（用法: sudo bash install-bundle.sh [--check-only] <bundle.tar.gz> [安装根]）" >&2; exit 2; }
CHECK_ONLY=0; pos=()
for a in "$@"; do
  case "$a" in --check-only) CHECK_ONLY=1 ;; -*) usage_die "未知参数: $a" ;; *) pos+=("$a") ;; esac
done
[ "${#pos[@]}" -le 2 ] || usage_die "位置参数过多（${#pos[@]} 个）"
BUNDLE=${pos[0]:-}
ROOT=${pos[1]:-/usr/lib/rockrobot3}
BIN=${RR3_INSTALL_BIN:-/usr/bin}

# 从 rrd 单元 ExecStart 取开关值（单元缺失 / 开关未写 = 空）。单元是部署面的
# 单点真值：安装根、profile、socket 都以它为准，脚本不再自持第二份缺省。
# 为什么函数里吞掉 systemctl 的非零：首装时单元可能尚未落地，裸管道在
# pipefail 下会把整条赋值判失败，set -e 当场退出——安装步骤一步都走不到。
unit_arg() {
  { systemctl cat rrd 2>/dev/null || true; } \
    | sed -n "s/^ExecStart=.*$1 \([^ ]*\).*/\1/p" | tail -1
}
SOCK=${RR3_BUS_PATH:-$(unit_arg --socket)}
SOCK=${SOCK:-/var/run/rock3-ipc.sock}

die() { echo "FAIL  $*" >&2; exit 1; }

# 意外退出必须可归因（批274）：`set -e` 下的裸命令失败不会经过 die/rollback，板侧只
# 看到退出码；先打失败命令与所在行，再让 shell 继续退出（与 install-smoke 批245 同款）。
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；装机树 ${ROOT}）" >&2' ERR

# 毫秒时钟（GNU date；本脚本只在 Linux systemd 宿主跑）。四段用时随成功/回滚行打印，
# 真板排障先看这一行：慢在停机、换树、二进制还是启动探针，不用猜。
now_ms() { date +%s%3N; }

[ -n "$BUNDLE" ] || die "用法: sudo bash install-bundle.sh <bundle.tar.gz> [安装根]"
[ -f "$BUNDLE" ] || die "部署包不存在: $BUNDLE"
[ "$(id -u)" -eq 0 ] || die "需 root（换装机树 + 重启 rrd）"
command -v systemctl >/dev/null || die "本机无 systemctl，发行版快路轨之外不走本脚本"
# 安装根形制门（S49-451）：词法先拒相对/./..；去尾斜杠后拒 /、符号链接与过浅
# 路径（/usr 等被 rm -rf 误删）；最后 canonicalize 收掉父链符号链接与重复斜杠。
case "$ROOT" in /*) ;; *) die "安装根必须是绝对路径: $ROOT" ;; esac
case "/$ROOT/" in */../* | */./*) die "安装根不得含 . 或 .. 分量: $ROOT" ;; esac
while [ "${ROOT%/}" != "$ROOT" ]; do ROOT=${ROOT%/}; done
[ -n "$ROOT" ] || die "安装根不得为 /"
[ ! -L "$ROOT" ] || die "安装根不得是符号链接: $ROOT"
ROOT=$(realpath -m -- "$ROOT") || die "安装根路径不可解析: $ROOT"
[ "$ROOT" != "/" ] || die "安装根不得为 /"
case "$ROOT" in /*/*) ;; *) die "安装根过浅（须至少两级，防误删 /usr 等）: $ROOT" ;; esac
# base 层前置（2026-11-27 批161/164）：bundle 不含也不装 unit，而停机窗口、profile
# 真值与健康探针全部锚在已装 unit 上——unit 缺失时下面的 systemctl stop 在 set -e 下
# 以 "Unit rrd.service not loaded" 中止，既走不到换树，也说不清缺的是哪一层。故在
# 动树之前 fail-closed，把"先装 deb"这一步点名到原因（批161 的 WARN 续行已被此取代：
# 它承诺的"继续"从未成立）。
if [ -z "$(unit_arg --socket)" ] && [ -z "$(unit_arg --profile)" ]; then
  die "未找到已装 rrd.service（bundle 不装 unit）——先按 README 装机节装 deb 铺 base 层，再换树"
fi

parent=$(dirname "$ROOT")
# 归档私有副本（S49-440）：清单/成员类型校验与解包必须针对同一份字节——原路径在
# `-tvzf` 与 `-xzf` 之间被换包时，root 解包会拿到未经校验的归档（符号链接逃逸）。
# 副本落在安装根父目录的 0700 临时目录（同文件系统，不占 /tmp 内存盘）。
pkgdir=$(mktemp -d "$parent/.rockrobot3-pkg.XXXXXX")
trap 'rm -rf "$pkgdir"' EXIT
ARC="$pkgdir/bundle.tar.gz"
cp -- "$BUNDLE" "$ARC"
# 包顶层目录名 = rockrobot3-<commit>；BUNDLE_VERSION 必须在顶层（A10 打包契约）。
# 清单先落变量再匹配：`tar | grep -q` 的早退会让 tar 吃 SIGPIPE，pipefail 下整
# 脚本会被 141 静默带走（2026-11-09 真板实测）。
list=$(tar -tzf "$ARC")
top=$(printf '%s\n' "$list" | sed -n '1s|/.*||p')
[ -n "$top" ] || die "部署包为空: $BUNDLE"
# 解包前逐条核对成员路径：全部落在 $top/ 之下且无 `..` 段——本脚本以 root 解包，
# 不得被归档内逃逸路径（绝对路径/../）写到安装树之外。
while IFS= read -r entry; do
  case "$entry" in
    "$top"|"$top"/*) ;;
    *) die "部署包含顶层目录之外的条目: ${entry}（拒绝解包）" ;;
  esac
  case "/$entry/" in
    */../*) die "部署包含 .. 路径段: ${entry}（拒绝解包）" ;;
  esac
done <<<"$list"
# 成员类型白名单：root 解包只允许普通文件与目录，symlink/hardlink/设备等一律拒
# （防止归档借链接成员把写入重定向到安装树之外）。
while IFS= read -r meta; do
  case "$meta" in
    [-d]*) ;;
    *) die "部署包含非普通文件/目录条目（拒绝解包）: ${meta}" ;;
  esac
done <<<"$(tar -tvzf "$ARC")"
grep -qx "$top/BUNDLE_VERSION" <<<"$list" \
  || die "部署包缺 $top/BUNDLE_VERSION（非 A10 版本化包）"
grep -qx "$top/bin/rrd" <<<"$list" || die "部署包缺 bin/rrd"

# 包内模块结构预检（批309）：缺 bin/manifest 的包在停 rrd **之前**拒掉——坏包不该
# 换来整机停机与一次回滚，也不该"换上去才发现少件"。
bmods=$(printf '%s\n' "$list" | sed -n "s#^$top/modules/\(rr3-[A-Za-z0-9_-]*\)/.*#\1#p" | sort -u)
[ -n "$bmods" ] || die "包内没有任何模块（modules/* 为空，拒绝换树）"
for m in $bmods; do
  grep -qx "$top/modules/${m}/module.toml" <<<"$list" \
    || die "包内缺 modules/${m}/module.toml（模块结构不完整，未停 rrd）"
  grep -qx "$top/modules/${m}/${m}" <<<"$list" \
    || die "包内缺 modules/${m}/${m}（模块二进制缺失，未停 rrd）"
done

# 期望模块集：从 rrd 单元命令行取 --profile，读其 [enabled_slots] 键（模块名）。
# 与"必需件预检"同批前移到**任何副作用之前**（批1186）：这两段只读包清单与 unit，
# 却原本排在 stage 创建/解包之后——`--check-only` 要能"只验不动"，校验就必须先于动树。
profile=$(unit_arg --profile)
expected=""
if [ -n "$profile" ] && [ -f "$profile" ]; then
  expected=$(awk '/^\[enabled_slots\]/{f=1;next} /^\[/{f=0} f && /^[A-Za-z0-9_-]+ *=/ {sub(/ *=.*/, ""); print}' "$profile")
fi

# 必需件预检（批311）：与解包后断言同源，但前移到停 rrd 之前——缺件不该换来停机。
for f in bin/rrd bin/rr3-ctl bin/rr3-ota-ctl contracts/messaging/topics.toml contracts/capability/slots.toml; do
  grep -qx "$top/$f" <<<"$list" || die "包内缺 ${f}（A10 必需件，未停 rrd）"
done
if [ -n "$profile" ]; then
  # unit 的 --profile 是装机路径（$ROOT/profiles/<kind>/<name>.toml，ADR-0034），
  # 包内相对路径 = 去掉安装根前缀。指到安装根之外的（运维/CI 的 unit drop-in
  # 把部署副本放 /etc）不属本包契约面：明示跳过，不按包内缺件判红。
  case "$profile" in
    "$ROOT"/*)
      prel=${profile#"$ROOT"/}
      grep -qx "$top/$prel" <<<"$list" \
        || die "包内缺 ${prel}（unit 的 --profile 不在包内，未停 rrd）"
      ;;
    *)
      echo "NOTE  unit 的 --profile 在安装根之外（${profile}）——部署面外部副本，包内校验跳过"
      ;;
  esac
fi

# 并发安装互斥（批1199）：整树换位、二进制替换、rrd 停机三件必须一起成立。两个
# install-bundle 同时跑会互相踩——双方都停 rrd、都 rename、都换二进制，落点按调度
# 定序，可能留下"新树 + 旧二进制"（或反过来）的哑机，正是 A10.2 原子性要禁的形态。
# 锁用 flock（内核级独占，进程退出/被杀即释放，不存在残留锁要清）；**拿不到就原地拒**：
# 不停 rrd、不动装机树——机器此刻归另一个安装者，插进去只会把两边都搞坏。
# 锁位按**机器**（不是按安装根）：真板只有一套 rrd 与一个 /usr/bin，跨根并发同样危险。
# 只读路径（--check-only）同样参与（批1211）：换树窗口内的树是"半旧半新"的瞬间态，
# 此刻预检出来的结论没有任何意义——与"没装过"区分不开，所以拿不到锁就直接说"安装
# 正在进行、稍后再验"，而不是给一份读不懂的通过/失败。
command -v flock >/dev/null \
  || die "本机无 flock（util-linux）：并发互斥无法建立，拒绝在可能撞车的前提下换树"
LOCK=${RR3_INSTALL_LOCK:-/run/rockrobot3-install.lock}
[ ! -L "$LOCK" ] && { [ ! -e "$LOCK" ] || [ -f "$LOCK" ]; } \
  || die "锁位 ${LOCK} 是符号链接或非普通文件（拒跟链/打开 FIFO 阻塞）——确认无安装进行后删除再重试"
: 2>/dev/null >>"$LOCK" \
  || die "无法创建安装互斥锁 ${LOCK}（用 RR3_INSTALL_LOCK 指到可写路径）"
exec 9>>"$LOCK"
if ! flock -n 9; then
  # 持锁 pid 是**提示**（写者正常退出后文件会留旧值，权威判据始终是 flock 本身）。
  owner=$( { [ -f "${LOCK}.owner" ] && [ ! -L "${LOCK}.owner" ] && head -c 32 "${LOCK}.owner"; } 2>/dev/null | tr -d '[:space:]' || true)
  owner=${owner:-未知}
  if [ "$CHECK_ONLY" = 1 ]; then
    die "已有安装在进行（锁 ${LOCK}，持锁进程 pid=${owner}）：预检在换树窗口内没有意义，等安装结束再验"
  fi
  die "已有安装在进行（锁 ${LOCK}，持锁进程 pid=${owner}）：本次未停 rrd、未动装机树"
fi
rm -f "${LOCK}.owner" 2>/dev/null || true; (set -C; printf '%s\n' "$$" >"${LOCK}.owner") || true

if [ "$CHECK_ONLY" = 1 ]; then
  echo "PASS  预检通过：${top} 结构/必需件/模块二进制齐（模块 ${bmods//$'\n'/ }；期望槽位 ${expected//$'\n'/ }）"
  echo "      check-only：未停 rrd、未动装机树（${ROOT}）——换树请去掉 --check-only 重跑同一条命令"
  exit 0
fi

stage=$(mktemp -d "$parent/.rockrobot3-new.XXXXXX")
backup="$parent/.rockrobot3-prev"
binbk="$parent/.rockrobot3-bin-prev"
cleanup() { rm -rf "$stage" "$pkgdir"; }
trap cleanup EXIT

# 二进制另存：旧装机树可能不带 bin/（历史装机只留 /usr/bin），回滚不能指望
# 树里有旧二进制——2026-11-09 真板实测：回滚换回旧树但 /usr/bin/rrd 仍是新版，
# 新 rrd + 旧 profile 直接崩溃循环。备份与树备份同生命周期。
rm -rf "$binbk"
mkdir -p "$binbk"
for b in rrd rr3-ctl rr3-ota-ctl; do
  [ -f "$BIN/$b" ] && cp -a "$BIN/$b" "$binbk/$b"
done

# 以现树为底（保留 brain 等未进包模块），再把本包覆盖上去
if [ -d "$ROOT" ]; then
  cp -a "$ROOT/." "$stage/"
else
  mkdir -p "$stage"
fi
tar -xzf "$ARC" -C "$stage" --strip-components=1
for f in bin/rrd bin/rr3-ctl bin/rr3-ota-ctl contracts/messaging/topics.toml; do
  [ -f "$stage/$f" ] || die "解包后缺 ${f}（包内容与 A10 契约不符）"
done

# 拉起旧版并确认（批1173 收成单点）：回滚与"换位失败后不得变哑"共用同一套口径——
# reset-failed 清 StartLimit 账（先前崩溃循环会把它打满，不清账时连旧版都起不来），
# start 后 3s 内判 active（0.1s 粒度，与健康探针同窗口量级）。
# 返回 0 = 已 active；1 = 未恢复。文案由调用方给（两种失败的原因不同）。
restart_old() {
  local i
  systemctl reset-failed rrd >/dev/null 2>&1 || true
  systemctl start rrd >/dev/null 2>&1 || true
  for i in $(seq 1 30); do
    systemctl is-active --quiet rrd && return 0
    sleep 0.1
  done
  return 1
}

# 二进制还原单点（批1174）：优先用本次备份，备份缺该件时退回树里的（历史装机可能
# 只留 /usr/bin，树里没有 bin/）。回滚与"首次安装失败"两条失败路径共用——它们的
# 差别只在有没有上一版树，**"别把二进制留在半更新态"是同一条契约**。
# 返回失败件数（批1182）：BIN 不可写（挂载点只读/介质只读）时还原本身会失败，
# 此时旧件往往**根本没被换掉**，还原失败并不等于状态坏了——所以是"记账交调用方
# 归因"，不是"就地失败"（就地失败会让回滚崩在还原里、rrd 停在停机态）。
restore_bins() {
  local b bad=0
  for b in rrd rr3-ctl rr3-ota-ctl; do
    if [ -f "$binbk/$b" ]; then
      install -m755 "$binbk/$b" "$BIN/$b" || bad=$((bad + 1))
    elif [ -f "$ROOT/bin/$b" ]; then
      install -m755 "$ROOT/bin/$b" "$BIN/$b" || bad=$((bad + 1))
    fi
  done
  return $bad
}

# 回滚带归因（批270）：板侧运维通常只读最后一行"已回滚"，不带原因就还得翻整段日志。
rollback() {
  local why="${1:-未知原因}" rb=0 note=""
  echo "FAIL  新树启动验证未过（${why}），回滚" >&2
  systemctl stop rrd >/dev/null 2>&1 || true
  rm -f "$BIN/.rrd.new" "$BIN/.rr3-ctl.new" "$BIN/.rr3-ota-ctl.new"
  rm -rf "$ROOT"
  if [ -d "$backup" ]; then
    mv "$backup" "$ROOT"
    restore_bins || rb=$?
    if [ "$rb" -gt 0 ]; then
      note="；二进制还原失败 ${rb} 件（${BIN} 可能不可写；旧件多半未被换掉，按运行态复核）"
    fi
    # 回滚后确认旧版真的在跑（批316）：树换回来不等于服务恢复——旧树也可能因部署面
    # 变化起不来；只报"已回滚"会让板侧误以为服务在跑。3s 内未 active 就把这半句点名。
    if restart_old; then
      die "已回滚到上一版（原因：${why}；rrd 已重新 active${note}；该树在 ${ROOT}，二进制备份在 ${binbk}；本次尝试 $(( $(now_ms) - T_STOP ))ms）"
    fi
    die "已回滚到上一版（原因：${why}；但 rrd 未恢复 active${note}——旧树也未起来，查 journalctl -u rrd；该树在 ${ROOT}，二进制备份在 ${binbk}；本次尝试 $(( $(now_ms) - T_STOP ))ms）"
  fi
  # 首次安装失败（批1174）：没有上一版树可回退，但**机器不能因此改变状态**——
  # 老实现只报"新树已删除"就退出：/usr/bin 已换成新包二进制（半更新态）、rrd 停在
  # 停机步骤上。二进制放回备份，再把 rrd 拉回（原先在跑就该继续跑；真首次装机
  # 此时没有可用树，如实说未起来）。还原失败同样只记账（批1182），不阻断拉起。
  restore_bins || rb=$?
  if [ "$rb" -gt 0 ]; then
    note="；二进制还原失败 ${rb} 件（${BIN} 可能不可写）"
  fi
  if restart_old; then
    die "首次安装失败且无上一版可回退（原因：${why}；新树已删除，机器原状态已恢复：rrd 已重新 active${note}；本次尝试 $(( $(now_ms) - T_STOP ))ms）"
  fi
  die "首次安装失败且无上一版可回退（原因：${why}；新树已删除${note}，rrd 未恢复 active（若为真首次装机，此时还没有可用的树）——查 journalctl -u rrd；本次尝试 $(( $(now_ms) - T_STOP ))ms）"
}

echo "安装 $top → ${ROOT}（rrd 停机窗口内整树换位）"
T_STOP=$(now_ms)
systemctl stop rrd
# Restart=always 会在超时被 SIGKILL 后自动拉起；停稳确认必须在换树之前，
# 否则"新树已就位、旧进程还在跑"的假窗口会把健康探针引到旧进程上。
for _ in $(seq 1 40); do
  systemctl is-active --quiet rrd || break
  sleep 1
done
systemctl is-active --quiet rrd && die "rrd 40s 内未停稳，放弃安装（机树未改动）"
STOP_MS=$(( $(now_ms) - T_STOP ))
# mktemp 建的是 0700：换位后整棵装机树会继承该权限，非 root 工具连
# rock3-profiles/contracts 都读不到。换位前显式归一为 0755（安装根是共享只读面）。
chmod 0755 "$stage"
T_SWAP=$(now_ms)
if [ -d "$ROOT" ]; then
  rm -rf "$backup"
  if ! mv "$ROOT" "$backup"; then
    # 换位第一步失败（批1173）：ROOT 是挂载点（真板上独立分区）或被别处占用时，
    # rename 直接 EBUSY。此时**旧树仍在原处**、二进制也没动，唯一被牺牲的是
    # rrd 已被停掉——旧实现把这一拍交给 ERR trap 裸退，机器人就停在"树没问题但
    # 服务不起"的哑状态（与"失败的安装不得让机器变哑"的契约相反）。
    # 不能走 rollback：它先 rm -rf "$ROOT"，会把唯一的一份树删掉；树与二进制本就
    # 零改动，只需把 rrd 拉回旧版（与回滚同一套"拉起并确认"口径）。
    if restart_old; then
      die "旧树换位失败（${ROOT} 可能是挂载点或被占用）；装机树与二进制均未改动，rrd 已恢复 active（本次尝试 $(( $(now_ms) - T_STOP ))ms）"
    fi
    die "旧树换位失败（${ROOT} 可能是挂载点或被占用）；装机树与二进制均未改动，但 rrd 未恢复 active——查 journalctl -u rrd（本次尝试 $(( $(now_ms) - T_STOP ))ms）"
  fi
fi
if ! mv "$stage" "$ROOT"; then
  # 换位第二步失败（批1173）：旧树已在 backup 里，交给统一回滚口径——它会把旧树
  # 与 /usr/bin 二进制一并还原并**重新拉起 rrd**。旧实现只把树搬回来就退出，
  # rrd 停在停机状态：换树失败被报成"装完了"，实际服务是哑的。
  rollback "新树换位失败（旧树已放回）"
fi
SWAP_MS=$(( $(now_ms) - T_SWAP ))

# 二进制替换同样在回滚保护内：这里失败若直接退出，会留下"新树 + 旧 rrd"
# 的半更新态，正是本脚本要消灭的故障面。
T_BIN=$(now_ms)
for b in rrd rr3-ctl rr3-ota-ctl; do
  install -m755 "$ROOT/bin/$b" "$BIN/.$b.new" \
    || rollback "二进制 ${b} 安装失败（${BIN} 不可写：只读介质/挂载点？）"
  mv -f "$BIN/.$b.new" "$BIN/$b" || rollback "二进制 ${b} 换位失败（${BIN} 不可写？）"
done
BIN_MS=$(( $(now_ms) - T_BIN ))
# 先前的崩溃循环会把 StartLimit 打满（Failed to start: start request repeated
# too quickly）；不清账的话新树第一次 start 就被拒，健康窗口还没开始就回滚。
T_BOOT=$(now_ms)
systemctl reset-failed rrd >/dev/null 2>&1 || true
# 崩溃重启计数基线（批255）：坏 rrd 起不来时 unit 在 Restart=always 下会反复拉起，
# 而 rr3-ctl 永远不应答——旧实现要空等满 30s 才回滚（实测 rollback≈32.6s）。
# 读 NRestarts（reset-failed 后归零）增量：涨了就是新树在崩，立即回滚并点名次数，
# 不再用固定窗口替一个已经确定的结论计时。
base_nr=$(systemctl show -p NRestarts --value rrd 2>/dev/null || echo 0)
base_nr=${base_nr#NRestarts=}
case $base_nr in (''|*[!0-9]*) base_nr=0 ;; esac
systemctl start rrd || rollback "systemctl start rrd 失败"

# 健康探针：30s 内 rrd 应答 status，且 enabled_slots 的每个模块都 running
# （批318：此前只查"名字出现 + 无 failed"，degraded/未起齐也会判过——与注释承诺
# 不一致；未 running 的模块名进回滚原因，板侧不用再翻 status）；
# 期间 NRestarts 增量即崩溃循环，提前结束窗口（省下的 30s 是排障时间的直接收益）。
# 0.2s 粒度（批319）：1s 粒度把就绪时刻向上取整，实测启动探针多等数百 ms；窗口仍
# 30s（150 拍），轮询只读 status，零副作用。
ok=0
crash=""
miss=""
for _ in $(seq 1 150); do
  nr=$(systemctl show -p NRestarts --value rrd 2>/dev/null || echo "$base_nr")
  nr=${nr#NRestarts=}
  case $nr in (''|*[!0-9]*) nr=$base_nr ;; esac
  if [ "$nr" -gt "$base_nr" ]; then
    crash=$((nr - base_nr))
    break
  fi
  if out=$("$BIN/rr3-ctl" --bus-path "$SOCK" status 2>/dev/null); then
    ok=1
    miss=""
    for m in $expected; do
      awk -v m="$m" '$1==m && $3=="running"{f=1} END{exit !f}' <<<"$out" \
        || miss="$miss $m"
    done
    [ -n "$miss" ] && ok=0
    # 只判 status 表的 PHASE 列（表头 NAME TASK PHASE；附加行形如 key = value）：
    # 整段子串匹配会把备注字段里的 failed 误判成模块失败。
    awk '$1=="NAME" && $2=="TASK" && $3=="PHASE"{h=1;next}
         h && NF==3 && $2!="=" && $3=="failed"{f=1}
         END{exit !f}' <<<"$out" && ok=0
    [ "$ok" -eq 1 ] && break
  fi
  sleep 0.2
done
if [ -n "$crash" ]; then
  rollback "rrd 崩溃重启 ${crash} 次（启动探针 $(( $(now_ms) - T_BOOT ))ms 内即判）"
fi
[ "$ok" -eq 1 ] || {
  why="30s 内未应答 status 或模块未全 running"
  [ -n "$miss" ] && why="${why}（未 running：${miss# }）"
  rollback "$why"
}
BOOT_MS=$(( $(now_ms) - T_BOOT ))

echo "PASS  新树已就位：$(sed -n 's/^commit=//p' "$ROOT/BUNDLE_VERSION")（停机 ${STOP_MS}ms / 换树 ${SWAP_MS}ms / 二进制 ${BIN_MS}ms / 启动探针 ${BOOT_MS}ms）"
# 诚实降级（2026-11-27 批164）：expected 取不到时旧文案打成"模块："空白，读起来像
# "零模块也验过了"。逐模块断言是本次探针的主体，缺它就必须说清只验到了哪一层。
if [ -n "$expected" ]; then
  echo "      模块：$(printf '%s ' $expected)"
elif [ -n "$profile" ]; then
  echo "      模块：未核对（unit 的 --profile 指向 ${profile}，该文件不存在或无可读槽位）"
else
  echo "      模块：未核对（unit 的 ExecStart 未声明 --profile，探针只验 rrd 应答）"
fi
echo "      上一版保留在 ${backup}（人工回滚：停 rrd → 换回该树与 bin/ 二进制）"
