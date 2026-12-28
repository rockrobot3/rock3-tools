#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# verify-board-config 的部署面清单册（S49-497 自 verify-board-config.sh 按职责拆出）。
# source 引入，不单独执行；依赖主册的全局量 UNIT_DIR/ETC_DIR（运行时解析）。
# 职责：仓内真值 → 「仓内相对路径|装机相对路径|口径」清单（模块 config / 装配单 /
# 契约册 / systemd unit / 板级资产 / hardware 真值集）与装机侧路径拼接、档位自洽前置。
#
# 部署面清单（机制单点·数据）：每行 `仓内相对路径|装机相对路径|口径`。
# 2026-11-16 扩面：此前只扫 rock3-modules/*/config*.toml 七件，而当天两个真实事故都落在
# 漏面上——① rock3-profiles/ 的 alsa_device 指向未接入声卡（interact 连崩 5 次降级）；
# ② systemd unit 的 ExecStartPre 从未铺到板上（#24 音量下限空转）。部署面漂移的
# 判据面必须覆盖"决定运行行为的三类文件"，否则门绿而现场坏。
# 口径 full = 逐字节；unit = 忽略 `ExecStart=` 行（rr3-pack 出包按 --profile 名改写
# 该行，逐字节比必然假红——口径差异是契约，不是例外）。
rr3_deploy_manifest() {
	local repo="$1" profile="${2:-}"
	rr3_manifest_modules "$repo"
	rr3_manifest_boards "$repo" "$profile"
	rr3_man_profiles "$repo" "$profile"
	rr3_man_contracts "$repo" "$profile"
	rr3_manifest_units "$repo"
	rr3_man_hardware "$repo" "$profile"
}

# 档位 → 仓内装配单相对路径（ADR-0034：rock3-profiles/<kind>/<name>.toml；兼容平铺
# rock3-profiles/<name>.toml——self-test/legacy 夹具）。找不到输出空。
rr3_profile_rel() {
	local repo="$1" name="$2" p
	if [ -f "$repo/rock3-profiles/$name.toml" ]; then
		printf 'rock3-profiles/%s.toml\n' "$name"
		return 0
	fi
	p="$(find "$repo/rock3-profiles" -mindepth 2 -maxdepth 2 -type f -name "$name.toml" -print -quit 2>/dev/null)"
	[ -n "$p" ] && printf '%s\n' "${p#"$repo"/}"
	return 0
}

# 档位 → 平台册名（[platform].chip）：派生单点。rr3_man_contracts 与
# rr3_profile_guard 都从这里取值，避免两处 sed 各自漂移。
rr3_chip_of() {
	sed -n '/^\[platform\]/,/^\[/s/^chip[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' \
		"$1" | head -n 1
}

# 档位面自洽（2026-11-27 批166）：--profile 的装配单不存在、或不带 [platform].chip、
# 或该芯片的平台册不在仓内时，rr3_deploy_manifest 会**静默少列**相应成员——漂移门
# 照样打绿，而没比的正是该档最要紧的几件。这里前置判不自洽，退出码 2 与用法错误同权。
rr3_profile_guard() {
	local repo="$1" profile="$2" rel chip
	rel="$(rr3_profile_rel "$repo" "$profile")"
	[ -n "$rel" ] || {
		printf '档位不存在：rock3-profiles/*/%s.toml（--profile 拼写？）\n' "$profile" >&2
		return 1
	}
	chip="$(rr3_chip_of "$repo/$rel")"
	[ -n "$chip" ] || {
		printf '档位 %s 无 [platform].chip——平台册无从对上\n' "$rel" >&2
		return 1
	}
	[ -f "$repo/rock3-hardware/soc/$chip.toml" ] || {
		printf '平台册缺件：rock3-hardware/soc/%s.toml（档位 %s 的 chip）\n' "$chip" "$profile" >&2
		return 1
	}
	# 机型册缺席会让比较面在重定向处中途崩掉（rc=1 与 DRIFT 同码且无点名）：与 chip/平台册同口径前置判。
	[ -f "$repo/rock3-hardware/machines/$profile.toml" ] || {
		printf '机型册缺件：rock3-hardware/machines/%s.toml（档位 %s）\n' "$profile" "$profile" >&2
		return 1
	}
	return 0
}

# 契约册与平台事实表：rr3-pack 随包装机、rrd 装载期直接读——漂了同样拒 boot。
# 四册名单与 rrd 代码里的 RR3_CONTRACT_BOOKS 同集（真值在代码；本表是部署侧
# 对账面，名单变化须同批改两处）。平台册按档位 [platform].chip 选一；无 --profile
# 的 legacy/多档模式不猜芯片，只比四册（平台册按 MISS 计会误报）。
rr3_man_contracts() {
	local repo="$1" profile="$2" b f chip="" rel
	for b in messaging/topics capability/slots capability/roles capability/devices; do
		[ -f "$repo/rock3-contracts/$b.toml" ] \
			&& printf 'rock3-contracts/%s.toml|contracts/%s.toml|full\n' "$b" "$b"
	done
	[ -n "$profile" ] || return 0
	rel="$(rr3_profile_rel "$repo" "$profile")"
	[ -n "$rel" ] || return 0
	chip="$(rr3_chip_of "$repo/$rel")"
	[ -n "$chip" ] || return 0
	f="$repo/rock3-hardware/soc/$chip.toml"
	[ -f "$f" ] && printf 'rock3-hardware/soc/%s.toml|hardware/soc/%s.toml|full\n' "$chip" "$chip"
	return 0
}

# 模块 config：每模块三份候选（默认 / esp32 档 / pi4b 档），存在即比。
rr3_manifest_modules() {
	local repo="$1" d f name
	for d in "$repo"/rock3-modules/*/; do
		[ -f "$d/config.toml" ] || continue
		name="$(basename "$d")"
		for f in config.toml config-esp32.toml config-pi4b.toml; do
			[ -f "$d$f" ] && printf 'rock3-modules/%s/%s|modules/%s/%s|full\n' "$name" "$f" "$name" "$f"
		done
	done
	return 0
}

# 板级资产：boards/<profile>/etc/** 是装机 /etc/** 的源（仓内唯一真值）。
# 指定 --profile 时只扫该档；未指定（legacy/self-test）扫全部。夹具没有
# boards/ 时 find 打空，合法跳过。
rr3_manifest_boards() {
	local repo="$1" profile="$2" board_root f rel
	board_root="$repo/rock3-base/os/distro/boards"
	[ -n "$profile" ] && board_root="$board_root/$profile"
	[ -d "$board_root" ] || return 0
	find "$board_root" -type f -path '*/etc/*' 2>/dev/null |
		while IFS= read -r f; do
			rel="${f#"$repo"/rock3-base/os/distro/boards/}"
			printf 'rock3-base/os/distro/boards/%s|%s|full\n' "$rel" "${rel#*/}"
		done
}

rr3_man_profiles() {
	local repo="$1" profile="$2" rel p
	if [ -n "$profile" ]; then
		rel="$(rr3_profile_rel "$repo" "$profile")"
		[ -n "$rel" ] && printf '%s|%s|full\n' "$rel" "${rel#rock3-}"
		return 0
	fi
	find "$repo/rock3-profiles" -type f -name '*.toml' ! -name 'index.toml' 2>/dev/null | sort |
		while IFS= read -r p; do
			rel="${p#"$repo"/}"
			printf '%s|%s|full\n' "$rel" "${rel#rock3-}"
		done
}

rr3_manifest_units() {
	local repo="$1" u
	for u in "$repo"/rock3-base/os/distro/units/*.service; do
		[ -f "$u" ] && printf 'rock3-base/os/distro/units/%s|units/%s|unit\n' "$(basename "$u")" "$(basename "$u")"
	done
	return 0
}

# 装载真值集的 hardware 面（机型册 + 共享 axis）：rr3-pack 随包落
# <装机根>/hardware/machines/…，rrd 装载期直接消费——它漂了 boot 就拒，
# 与模块 config 同权必须比对（2026-11-27 批149：此前漏扫，门绿而 wiring 可漂）。
rr3_man_hardware() {
	local repo="$1" profile="$2" hw name
	if [ -n "$profile" ]; then
		hw="$repo/rock3-hardware/machines/$profile.toml"
		rr3_manifest_hw_one "$profile" "$hw"
		return 0
	fi
	for hw in "$repo"/rock3-hardware/machines/*.toml; do
		[ -f "$hw" ] || continue
		name="$(basename "$hw" .toml)"
		rr3_manifest_hw_one "$name" "$hw"
	done
}

# 单档 hardware 两条目：机型册 <machine>.toml 与本机前缀轴档 axis/<machine>-*.toml。
rr3_manifest_hw_one() {
	local name="$1" hw="$2" f axis_dir
	printf 'rock3-hardware/machines/%s.toml|hardware/machines/%s.toml|full\n' "$name" "$name"
	axis_dir="$(dirname "$hw")/axis"
	for f in "$axis_dir"/"$name"-*.toml; do
		[ -f "$f" ] && printf 'rock3-hardware/machines/axis/%s|hardware/machines/axis/%s|full\n' \
			"$(basename "$f")" "$(basename "$f")"
	done
	return 0
}

# 装机侧路径：unit 住系统目录（非装机根下），板级资产住 /etc 目录（--etc-dir
# 可重定位，供 self-test/staging 用），其余按装机根拼接。
rr3_inst_path() {
	local root="$1" rel="$2"
	case "$rel" in
	units/*) printf '%s/%s\n' "$UNIT_DIR" "${rel#units/}" ;;
	etc/*) printf '%s/%s\n' "$ETC_DIR" "${rel#etc/}" ;;
	/*) printf '%s\n' "$rel" ;;
	*) printf '%s/%s\n' "$root" "$rel" ;;
	esac
}
