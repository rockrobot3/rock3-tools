#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# verify-board-config —— 装机面部署漂移门（批N38 件二，2026-11-02；2026-11-16 扩面）。
#
# 为什么需要它：批N37 现场批的 VAD 结构性失效，根因不是代码 bug，而是**仓内 config
# 已重标（10-31 深夜 500/400/500）而板上的装机副本仍是 10-21 旧档（650/700/650）**——
# 10-31 的重标只进了仓，从没铺到部署面；而模块启动只打印"来源路径"，不比内容，
# 所以旧档静默生效、症状表现为"怎么喊都没反应"。
#
# 比对面（部署面四类，见 rr3_deploy_manifest）：模块 config（含 esp32/pi4b 形态档）、
# 装配单 rock3-profiles/*.toml、systemd unit（口径忽略 ExecStart= 行）、板级资产
# （rock3-base/os/distro/boards/<profile>/etc/** → 装机 /etc/**，2026-11-22 收编后新增）。
# 2026-11-16 扩面前只比 7 件 config，而当天两起现场事故恰好落在另两类上：装配单
# alsa_device 指向未接入声卡、unit 的 ExecStartPre 未铺。
#
# 本脚本把"仓内真值 ↔ 装机副本"的比对收敛成**唯一实现**（机制面单点）：
# 逐文件 sha256 判等，缺件即漂移；调用方（build-onboard 报告段 / 板上线 runbook）
# 只决定"漂移之后怎么办"（策略面）——脚本不自动改任何文件。
#
# 用法:
#   verify-board-config.sh --repo <仓根> --remote <user@host> [--root <装机根>] [--unit-dir <unit 目录>] [--etc-dir <etc 目录>] [--profile <机型>]
#   verify-board-config.sh --repo <仓根> --local <装机根> [--unit-dir <unit 目录>] [--etc-dir <etc 目录>] [--profile <机型>]
#   verify-board-config.sh --self-test
#
# 判据:
#   PASS   仓与装机 sha256 一致（unit 口径忽略 ExecStart= 行）
#   DRIFT  两边都存在但内容不同（打印两枚 sha 供对表）
#   MISS   装机缺件（模块开机即读同目录 config，缺件必重启环——按漂移同权）
#   退出码: 0 全等 / 1 有漂移或缺件 / 2 用法错误或远端不可达（未定）/ 3 self-test 失败
#
# 装机根缺省 /usr/lib/rockrobot3（两轨同根：deb 与 buildroot 安装位一致的纪律），
# unit 目录缺省 /lib/systemd/system，etc 目录缺省 /etc。
# --profile 只比该机型装配单与其板级资产（deb 按机型只装一份 rock3-profiles/<name>.toml）；
# 不传则扫全部装配单（legacy/多档镜像自测）。
set -euo pipefail
. "$(dirname "$0")/verify-board-config.manifest.sh"

DEFAULT_ROOT=/usr/lib/rockrobot3
DEFAULT_UNIT_DIR=/lib/systemd/system
DEFAULT_ETC_DIR=/etc

usage() {
	sed -n '3,34p' "$0" | sed 's/^# \{0,1\}//' || true
	exit 2
}

hash_stdin() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum | awk '{print $1}'
	else
		shasum -a 256 | awk '{print $1}'
fi
}

# 取一侧摘要：口径 unit 先滤掉 ExecStart= 行（sed 恒 0 退出，不用 grep 的 1）。
rr3_hash_local() {
	if [ "$2" = unit ]; then sed -e '/^ExecStart=/d' "$1" | hash_stdin; else hash_stdin <"$1"; fi
}

# 远端摘要脚本（批176）：一条 ssh 取回整份清单（此前逐件 ssh 单档 16~19 次握手，
# Wi-Fi 板上每次重认证等半分钟）；摘要在远端算，只回传 `<装机路径>\t<sha>`，缺件回
# `<路径>\tMISS`；路径经 `printf %q` 转义（S49-439：单引号拼接遇 `'` 即断串并注入）。
rr3_remote_script() {
	local root="$1" list="$2" inst_p kou
	printf '%s\n' "h() { if command -v sha256sum >/dev/null 2>&1; then sha256sum | awk '{print \$1}'; else shasum -a 256 | awk '{print \$1}'; fi; }"
	while IFS='|' read -r repo_rel inst_rel kou; do
		[ -n "$repo_rel" ] || continue
		inst_p="$(printf '%q' "$(rr3_inst_path "$root" "$inst_rel")")"
		if [ "$kou" = unit ]; then
			printf "if [ -f %s ]; then printf '%%s\\t%%s\\n' %s \"\$(sed -e '/^ExecStart=/d' %s | h)\"; else printf '%%s\\tMISS\\n' %s; fi\n" \
				"$inst_p" "$inst_p" "$inst_p" "$inst_p"
		else
			printf "if [ -f %s ]; then printf '%%s\\t%%s\\n' %s \"\$(h < %s)\"; else printf '%%s\\tMISS\\n' %s; fi\n" \
				"$inst_p" "$inst_p" "$inst_p" "$inst_p"
		fi
	done <<EOF
$list
EOF
}

# 一次取回；255 = ssh 传输层失败（不可达/认证失败），调用方按"未定"处理，
# 不把整份清单打成 MISS（那会把"网不通"读成"板上全漂"）。ssh 的 stderr 留尾行
# 透出（S49-497）：只报"不可达"分不清超时、认证失败还是端口拒绝。
rr3_remote_fetch() {
	local target="$1" root="$2" list="$3" out="$4" errf rc=0 tail_line
	errf="$(mktemp)" || return 1
	rr3_remote_script "$root" "$list" | ssh "$target" 'bash -s' >"$out" 2>"$errf" || rc=$?
	if [ "$rc" -eq 0 ]; then
		rm -f "$errf"
		return 0
	fi
	tail_line="$(tail -n 1 "$errf" 2>/dev/null | cut -c1-200)"
	rm -f "$errf"
	[ -n "$tail_line" ] && printf 'ssh 报错: %s\n' "$tail_line" >&2
	[ "$rc" -eq 255 ] && return 255
	return 1
}

# 从取回表里按路径取摘要（无此行 = 远端没报，按缺件计）。
rr3_remote_lookup() {
	awk -F'\t' -v p="$2" '$1 == p { print $2; exit }' "$1"
}

# 远端摘要清单（批555 从 verify 抽出）：成功时把临时文件路径写 stdout；失败退 2。
rr3_remote_digests() { # <target> <root> <list>
	local target=$1 root=$2 list=$3 digests
	digests="$(mktemp)" || {
		echo "mktemp 失败：远端摘要表无法落盘（TMPDIR 不可写？）" >&2
		return 2
	}
	if ! rr3_remote_fetch "$target" "$root" "$list" "$digests"; then
		rm -f "$digests"
		echo "远端不可达：${target}（ssh 传输失败）——无法判定漂移，按未定处理" >&2
		return 2
	fi
	printf '%s' "$digests"
}

# 单件比对（批555 抽出）：输出 PASS/DRIFT/MISS 行，返回 1 = 漂移或缺件。
rr3_cmp_one() { # <repo> <root> <mode> <digests> <repo_rel> <inst_rel> <kou>
	local repo=$1 root=$2 mode=$3 digests=$4 repo_rel=$5 inst_rel=$6 kou=$7
	local repo_p inst_p a b
	repo_p="$repo/$repo_rel"
	inst_p="$(rr3_inst_path "$root" "$inst_rel")"
	a="$(rr3_hash_local "$repo_p" "$kou")"
	if [ "$mode" = remote ]; then
		b="$(rr3_remote_lookup "$digests" "$inst_p")"
	else
		if [ -f "$inst_p" ]; then b="$(rr3_hash_local "$inst_p" "$kou")"; else b=""; fi
	fi
	if [ -z "$b" ] || [ "$b" = MISS ]; then
		printf 'MISS  %s  装机缺件（%s）\n' "$repo_rel" "$inst_p"
		return 1
	elif [ "$a" != "$b" ]; then
		printf 'DRIFT %s  仓=%s 装机=%s\n' "$repo_rel" "${a:0:12}" "${b:0:12}"
		return 1
	fi
	printf 'PASS  %s  sha=%s\n' "$repo_rel" "${a:0:12}"
	return 0
}

# 逐件比对（实现单点；调用方只管结果）
verify() {
	local repo="$1" mode="$2" target="$3" root="$4" profile="${5:-}"
	local drift=0 checked=0 list repo_rel inst_rel kou digests=""

	if [ -n "$profile" ]; then
		rr3_profile_guard "$repo" "$profile" || return 2
	fi
	list="$(rr3_deploy_manifest "$repo" "$profile")"
	if [ "$mode" = remote ]; then
		digests="$(rr3_remote_digests "$target" "$root" "$list")" || return 2
	fi
	while IFS='|' read -r repo_rel inst_rel kou; do
		[ -n "$repo_rel" ] || continue
		checked=$((checked + 1))
		rr3_cmp_one "$repo" "$root" "$mode" "$digests" "$repo_rel" "$inst_rel" "$kou" \
			|| drift=$((drift + 1))
	done <<EOF
$list
EOF

	[ -n "$digests" ] && rm -f "$digests"
	if [ "$checked" -eq 0 ]; then
		echo "仓内未找到任何部署面文件（--repo 指错？）" >&2
		return 2
	fi
	printf '\n比对 %d 件：漂移/缺件 %d 件\n' "$checked" "$drift"
	if [ "$drift" -ne 0 ]; then
		echo "结论：装机面与仓内不一致——重装包（dpkg -i）或重新铺镜像后再跑本工具确认"
		return 1
	fi
	echo "结论：装机面（模块 config / 装配单 / 契约册 / systemd unit / 板级资产 / hardware 真值集）与仓内一致"
	return 0
}

MODE="" REPO="" TARGET="" ROOT="$DEFAULT_ROOT" UNIT_DIR="$DEFAULT_UNIT_DIR" \
	ETC_DIR="$DEFAULT_ETC_DIR" PROFILE=""
while [ "$#" -gt 0 ]; do
	case "$1" in
	--repo | --remote | --local | --root | --unit-dir | --etc-dir | --profile)
		[ "$#" -ge 2 ] || { printf '参数 %s 缺值\n' "$1" >&2; usage; }
		;;
	esac
	case "$1" in
	--repo)
		REPO="$2"
		shift 2
		;;
	--remote)
		MODE=remote
		TARGET="$2"
		shift 2
		;;
	--local)
		MODE=local
		TARGET="$2"
		shift 2
		;;
	--root)
		ROOT="$2"
		shift 2
		;;
	--unit-dir)
		UNIT_DIR="$2"
		shift 2
		;;
	--etc-dir)
		ETC_DIR="$2"
		shift 2
		;;
	--profile)
		PROFILE="$2"
		shift 2
		;;
	--self-test)
		# 夹具与用例按职责独立成册（2026-11-27 批170 拆出）：主文件只留判据机制，
		# 自检册以同一 shell 源入（verify/rr3_* 与 UNIT_DIR/ETC_DIR 都在作用域内）。
		. "$(dirname "$0")/verify-board-config.selftest.sh"
		self_test
		exit $?
		;;
	*)
		usage
		;;
	esac
done
if [ -z "$REPO" ] || [ -z "$MODE" ]; then
	usage
fi

if [ "$MODE" = local ]; then
	verify "$REPO" local "$TARGET" "$TARGET" "$PROFILE"
else
	verify "$REPO" remote "$TARGET" "$ROOT" "$PROFILE"
fi
