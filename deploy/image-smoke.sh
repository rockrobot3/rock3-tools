#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# image-smoke —— 发布镜像的两段冒烟（文件面 / 运行面）。
#
# 为什么单点：判据此前只住在 publish.yml 的两段内联 shell 里，本地无法复跑，
# 改一次判据只能靠"打标签→等 CI"往返验证。本脚本把两段收成唯一实现，CI 与
# 本地同源；两段各自独立退出，失败归因不混（容器起不来 / 装机树缺件 /
# 二进制不可执行 / 六模块未起齐 / 出现拒绝 boot）。
#
# 用法:
#   image-smoke.sh file <镜像>   文件面：装机树三件存在 + rrd --help 输出用法
#   image-smoke.sh run  <镜像>   运行面：影子装机根 sim 探测档，六模块真起且零拒绝
#
# 环境:
#   RR3_SMOKE_ALLOW_SKIP=1  无 docker 时打 SKIP 并退 0（本机开发用）。
#                           不设时缺 docker 即红——CI 不得以 SKIP 充绿。
#
# 装配单不能搬单文件到 /tmp：rrd 的 modules-root = 装配单路径的祖父目录
# （profile/boot/load.rs 的定位判据），单文件复制会让模块发现面打空。故运行面
# 复制整棵装机树做影子根，只在副本上改 hal_backend（镜像内原件不动）。
set -euo pipefail
trap 'echo "FAIL  意外退出：${BASH_COMMAND}（行 ${LINENO}；子命令 ${1:-未定}；镜像 ${2:-未定}）" >&2' ERR

# 宿主侧日志用 mktemp 独占，避免并发运行互相覆盖；退出即清理。
SMOKE_LOG=""
cleanup() {
	[ -z "${SMOKE_LOG}" ] || rm -f "${SMOKE_LOG}"
}
trap cleanup EXIT

usage() {
	sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//' || true
	exit "${1:-2}"
}

# docker 缺席时按纪律处理：显式 SKIP（本地）或红（CI）。
rr3_need_docker() {
	if command -v docker >/dev/null 2>&1; then
		return 0
	fi
	if [ "${RR3_SMOKE_ALLOW_SKIP:-0}" = 1 ]; then
		echo "SKIP  未安装 docker，跳过镜像冒烟（RR3_SMOKE_ALLOW_SKIP=1）"
		exit 0
	fi
	echo "::error title=image-smoke::未安装 docker——CI 不得以 SKIP 充绿"
	exit 1
}

# docker 执行口（S49-483）：统一加 120s 超时（挂死容器不拖死 CI）与输出封顶
# （`head -c` 边读边截，异常镜像洪泛不撑爆宿主内存/磁盘）；超顶返回 90 并
# 在日志尾留点名行，调用方据此报"输出超长"而不是误报缺件/用法缺失。
# 超时点名（S49-508）：rc=124 在日志尾补一行"docker 超时"——否则调用方只报
# "未起齐（rc=124）"，把容器挂死误读成模块没起；时长可用 RR3_SMOKE_TIMEOUT 注入
# （自检用 1s，不真等 120s）。
rr3_drun() { # <cap 字节> <日志文件> <docker 参数…>
	local cap="$1" log="$2" rc=0 t
	shift 2
	t="${RR3_SMOKE_TIMEOUT:-120}"
	# 正整数门（含 0 拒）：GNU timeout 0 等于「不设超时」，挂死容器会拖死 CI。
	if ! { case "$t" in '' | *[!0-9]*) false ;; *) [ "$t" -gt 0 ] ;; esac; }; then
		echo "::error title=image-smoke::RR3_SMOKE_TIMEOUT 须为正整数（实得 '${t}'）"
		exit 2
	fi
	if command -v timeout >/dev/null 2>&1; then
		timeout "$t" docker run "$@" 2>&1 | head -c $((cap + 1)) >"$log" || rc=$?
	else
		docker run "$@" 2>&1 | head -c $((cap + 1)) >"$log" || rc=$?
	fi
	if [ "$(wc -c <"$log" 2>/dev/null || echo 0)" -gt "$cap" ]; then
		printf '\n（docker 输出超长 >%sB，已截断；疑似异常镜像）\n' "$cap" >>"$log"
		return 90
	fi
	if [ "$rc" -eq 124 ]; then
		printf '\n（docker 超时 >%ss 被终止：容器挂死或镜像异常）\n' "$t" >>"$log"
	fi
	return "$rc"
}

# 文件面：三条断言各自独立（缺件 / 不可执行），失败自带现场。
rr3_smoke_file() {
	local img="$1" log rc=0 brief
	log="$(mktemp "${TMPDIR:-/tmp}/rr3-img-file.XXXXXX")" || exit 1
	SMOKE_LOG="$log"
	rr3_drun 262144 "$log" --rm --entrypoint sh "$img" -c '
			test -x /usr/bin/rrd || { echo "缺 /usr/bin/rrd"; exit 1; }
			test -f /usr/lib/rockrobot3/contracts/messaging/topics.toml || { echo "缺 rock3-contracts/messaging/topics.toml"; exit 1; }
			test -f /usr/lib/rockrobot3/profiles/variants/distro.toml || { echo "缺 rock3-profiles/variants/distro.toml"; exit 1; }
		' || rc=$?
	if [ "$rc" -eq 90 ]; then
		echo "::error title=image-smoke::文件面 docker 输出超长（>256KiB，疑似异常镜像）"
		exit 1
	fi
	if [ "$rc" -ne 0 ]; then
		brief="$(tail -6 "$log" | tr '\n' ' ')"
		echo "::error title=image-smoke::文件面探测失败（rc=${rc}；镜像拉不起/跑不起或缺件）：${brief:0:600}"
		exit 1
	fi
	# rrd --help 的退出码是 1（缺装配面属用法错），故判输出而不是退出码。
	rr3_drun 262144 "$log" --rm "$img" --help || rc=$?
	if [ "$rc" -eq 90 ]; then
		echo "::error title=image-smoke::rrd --help 输出超长（>256KiB，疑似异常镜像）"
		exit 1
	fi
	if [ "$rc" -ne 0 ] && [ "$rc" -ne 1 ]; then
		brief="$(tail -6 "$log" | tr '\n' ' ')"
		echo "::error title=image-smoke::rrd --help 探测失败（rc=${rc}）：${brief:0:600}"
		exit 1
	fi
	sed -n '1,3p' "$log"
	if ! grep -q "用法: rrd" "$log"; then
		brief="$(sed -n '1,3p' "$log" | tr '\n' ' ')"
		echo "::error title=image-smoke::镜像内 rrd 未打印用法（rc=${rc}）：${brief:0:600}"
		exit 1
	fi
	echo "PASS  文件面：$img 可执行且装机树完整"
}

# 容器内运行面脚本（判据单源；拆为顶层常量，函数体保持 <50 行）。
RUN_SH=$(cat <<'EOS'
		set -e
		cp -a /usr/lib/rockrobot3 /tmp/rr3root
		sed -i "s/^hal_backend = \"linux\"/hal_backend = \"sim\"/" /tmp/rr3root/profiles/variants/distro.toml
		grep -q "hal_backend = \"sim\"" /tmp/rr3root/profiles/variants/distro.toml
		RR3_DATA_DIR=/tmp RR3_BRAIN_CLOUD=mock RR3_PROBE=sim \
			/usr/bin/rrd --socket /tmp/s.rrd \
				--contracts /tmp/rr3root/contracts \
				--profile /tmp/rr3root/profiles/variants/distro.toml >/tmp/rrd.log 2>&1 &
		pid=$!
		ok=""
		for _ in $(seq 1 45); do
			n=0
			# 镜像的模块集是发布策略（同 stage-image）；此处按镜像应含的全集断言。
			for m in act brain connect interact sense power; do
				grep -q "spawn rr3-$m pid=" /tmp/rrd.log && n=$((n+1))
			done
			[ "$n" -eq 6 ] && ok=1 && break
			sleep 1
		done
		if [ -z "$ok" ]; then
			echo "FAIL 六模块未起齐"
			tail -30 /tmp/rrd.log
			kill $pid 2>/dev/null || true
			exit 1
		fi
		if grep -q "拒绝 boot" /tmp/rrd.log; then
			echo "FAIL 出现拒绝 boot"
			grep -n "拒绝 boot" /tmp/rrd.log | head -5
			tail -10 /tmp/rrd.log
			kill $pid 2>/dev/null || true
			exit 1
		fi
		kill $pid 2>/dev/null || true
		echo "PASS 六模块起齐且零拒绝"
EOS
)

# 运行面：sim 探测档真起 rrd，六模块全 spawn、零拒绝。
rr3_smoke_run() {
	local img="$1" rc=0 brief
	SMOKE_LOG="$(mktemp "${TMPDIR:-/tmp}/rr3-img-smoke.XXXXXX")"
	rr3_drun 1048576 "$SMOKE_LOG" --rm --entrypoint sh "$img" -c "$RUN_SH" || rc=$?
	if [ "$rc" -eq 90 ]; then
		echo "::error title=image-run-smoke::运行面 docker 输出超长（>1MiB，疑似异常镜像）"
		exit 1
	fi
	if [ "$rc" -ne 0 ]; then
		echo "--- 运行面日志尾部 ---"
		tail -30 "$SMOKE_LOG" || true
		brief="$(tail -12 "$SMOKE_LOG" 2>/dev/null | tr '\n' ' ')"
		echo "::error title=image-run-smoke::未起齐（rc=${rc}）：${brief:0:700}"
		exit 1
	fi
	tail -2 "$SMOKE_LOG"
	echo "PASS  运行面：$img 六模块起齐且零拒绝"
}

# 自检子例：跑一次自身，核对期望退出码与点名关键词；envarg 空串=不注环境。
rr3_st_case() { # <标签> <期望码> <关键词> <env 赋值> <参数…>
	local label="$1" want="$2" needle="$3" envarg="$4" rc=0 out
	shift 4
	if out=$(env ${envarg:+"$envarg"} PATH="$shim:$PATH" bash "$self" "$@" 2>&1); then rc=0; else rc=$?; fi
	if [ "$rc" -eq "$want" ] && grep -qF -- "$needle" <<<"$out"; then
		return 0
	fi
	echo "FAIL  image-smoke self-test/${label}（rc=${rc} 期望 ${want}；输出=${out:0:200}）" >&2
	return 1
}

# 自检（S49-483）：PATH 垫片 docker 注入两类失败——daemon 报错须带原因（不得误报
# "装机树缺件"）、--help 洪泛超 256KiB 须拒（不整段缓冲）。无需真 docker/镜像。
rr3_selftest() {
	local td shim self out rc
	td=$(mktemp -d "${TMPDIR:-/tmp}/rr3-img-st.XXXXXX") || return 1
	trap 'rm -rf "${td:-}"' EXIT
	shim="$td/bin"
	mkdir -p "$shim"
	self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
	cat >"$shim/docker" <<'EOS'
#!/bin/sh
[ "$1" = "run" ] || { echo "unknown flag: $1" >&2; exit 125; }
echo "Error response from daemon: No such image: fake" >&2
exit 125
EOS
	chmod +x "$shim/docker"
	rr3_st_case 'docker 失败未带原因' 1 'No such image' '' file fake || return 1
	cat >"$shim/docker" <<'EOS'
#!/bin/sh
case "$*" in
*--help*) head -c 300000 /dev/zero | tr '\0' x; echo "用法: rrd"; exit 1 ;;
*) exit 0 ;;
esac
EOS
	chmod +x "$shim/docker"
	rr3_st_case '--help 洪泛未拒' 1 '超长' '' file fake || return 1
	cat >"$shim/docker" <<'EOS'
#!/bin/sh
exec sleep 5
EOS
	chmod +x "$shim/docker"
	rr3_st_case 'docker 超时未点名' 1 'docker 超时' RR3_SMOKE_TIMEOUT=1 file fake || return 1
	rr3_st_case 'TIMEOUT=0 未拒' 2 '须为正整数' RR3_SMOKE_TIMEOUT=0 file fake || return 1
	rr3_st_case '--help 未 rc=0 打用法' 0 '用法:' '' --help || return 1
	rc=0; out=$(bash "$self" --help 2>&1) || rc=$?
	if [ "$rc" -ne 0 ] || grep -qF 'set -euo' <<<"$out"; then
		echo "FAIL  image-smoke self-test/--help 泄实现行（rc=${rc}）" >&2; return 1
	fi
	echo "PASS  image-smoke 自检 5/5（docker 失败带原因；--help 洪泛拒；超时点名；TIMEOUT=0 拒；--help rc=0）"
}

if [ "${1:-}" = "--self-test" ]; then
	rr3_selftest
	exit $?
fi
case "${1:-}" in -h|--help) usage 0 ;; esac
[ "$#" -eq 2 ] || usage
case "$1" in
file)
	rr3_need_docker
	rr3_smoke_file "$2"
	;;
run)
	rr3_need_docker
	rr3_smoke_run "$2"
	;;
*) usage ;;
esac
