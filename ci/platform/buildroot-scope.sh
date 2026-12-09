#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Buildroot 镜像面判定（批351）：一次推送是否触及镜像面，以及"触及但漏标记"的强制面。
#
# 为什么需要它：image job 是小时级重活，原先只在提交信息带 [buildroot-full]、v* 标签
# 或手动触发时才跑。改了 board/configs/镜像判据脚本却漏 marker 时，run 只跑 dtb 门
# 仍报 success——"改了镜像面却没跑镜像"是假绿（2026-11-29 批350 实证：head
# 554fc15d 的 run 46179219176 仅 dtb job，结论 success）。本脚本把判定收成单点：
# 工作流只取数（before/head/event/ref/提交信息），判定与自检都住这里。
#
# 用法:
#   buildroot-scope.sh --base <sha|空> --head <sha> --event <名> --ref <refs/…> \
#       --msg-file <提交信息文件>
#   buildroot-scope.sh --self-test
# 输出: 第一行 image=true|false（其余为 NOTE/PASS/::error 行）。
# 退出码: 0 = 放行；1 = 触及镜像面但提交信息缺 [buildroot-full]（附补法）；2 = 用法错。
set -euo pipefail

# 自检时子壳会 cd 进临时仓：入口必须用绝对路径，相对 `$0` 在切换目录后失效。
SELF="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"

# 镜像输入面路径（与 .github/workflows/buildroot.yml 的 push.paths 同源；两处同改）。
# 前缀 rock3-base/os/buildroot/ 覆盖 defconfig/board/patches；其余是本轨消费的**产物与
# 发布**脚本——脚本改了不跑镜像 = "判据改了没人执行"，正是本判定要关的面。
# 本脚本自身**不在**集内（批557）：准入判据只决定"是否跑镜像"、不改镜像字节，其
# 自检由 gate 的 scripts 腿每次跑；`log-digest.sh` 只做失败归因，同样不在镜像面
# （批455/458）。
rr3_scope_hit() {
  printf '%s\n' "$1" | grep -qE '^(rock3-base/os/buildroot/|rock3-tools/ci/platform/buildroot-image-check\.sh$|rock3-tools/ci/platform/cross-artifacts\.sh$|rock3-tools/ci/lib/release-tag\.sh$|rock3-tools/deploy/ota-bundle\.sh$|\.github/workflows/buildroot\.yml$)'
}

# 提交信息含全量标记。
rr3_scope_marker() {
  grep -qF '[buildroot-full]' "$1"
}

# 差集取数：有可比基点才输出文件名（返回 0）；无基点返回 1（调用方按触及处理）。
rr3_scope_changed() {
  local base="$1" head="$2"
  if [ -n "$base" ] && [ "$base" != "0000000000000000000000000000000000000000" ] \
    && git cat-file -e "${base}^{commit}" 2>/dev/null; then
    git diff --name-only "$base" "$head"
    return 0
  fi
  return 1
}

# 判定主体：base head event ref msg_file
rr3_scope_decide() {
  local base="$1" head="$2" event="$3" ref="$4" msg_file="$5" files
  if ! files="$(rr3_scope_changed "$base" "$head")"; then
    echo "image=true"
    echo "NOTE  无可比基点（新分支首推/强推）——按触及镜像面处理"
    return 0
  fi
  if [ -z "$files" ] || ! rr3_scope_hit "$files"; then
    echo "image=false"
    return 0
  fi
  echo "image=true"
  case "$event:$ref" in
    push:refs/tags/v*) echo "NOTE  发布标签：镜像 job 由 tag 条件触发，不要求提交标记" ;;
    push:*)
      if ! rr3_scope_marker "$msg_file"; then
        echo "::error title=br-full-required::本次推送触及镜像面（rock3-base/os/buildroot/ 或镜像判据脚本）但提交信息缺 [buildroot-full]：补标记后重推同一改动，或 workflow_dispatch 手动触发全量镜像"
        return 1
      fi
      ;;
  esac
  return 0
}

# 自检用例跑动器：在临时仓里执行本脚本（cd 进仓，差集取数才落在夹具上）。
rr3_sc_run() {
  local dir="$1" base="$2" head="$3" event="$4" ref="$5" msg="$6"
  ( cd "$dir" && bash "$SELF" --base "$base" --head "$head" --event "$event" \
      --ref "$ref" --msg-file "$msg" )
}

# 单例判据：名称 / 期望退出码 / 期望首行 / 期望命中（空=不查）/ 五个入参。
rr3_sc_case() {
  local name="$1" want_rc="$2" want_line="$3" want_grep="$4"
  local base="$5" head="$6" event="$7" ref="$8" msg="$9" out rc
  out="$(rr3_sc_run "$RR3_SC_DIR" "$base" "$head" "$event" "$ref" "$msg" 2>&1)" && rc=0 || rc=$?
  if [ "$rc" -ne "$want_rc" ] || [ "$(printf '%s\n' "$out" | head -1)" != "$want_line" ] \
    || { [ -n "$want_grep" ] && ! printf '%s\n' "$out" | grep -q "$want_grep"; }; then
    echo "FAIL  self-test/${name}（rc=${rc} 期望 ${want_rc}）: $out"
    return 1
  fi
  echo "PASS  self-test/${name}"
  return 0
}

# 自检仓与提交信息（批555 从 selftest 抽出）：四个头与两份提交信息一次建好，
# 路径/头写 RR3_SC_* 全局——trap 在函数返回后执行，局部变量已出栈。
rr3_sc_repo() {
  RR3_SC_DIR="$(mktemp -d "${TMPDIR:-/tmp}/rr3-scope.XXXXXX")"
  trap "rm -rf '$RR3_SC_DIR'" EXIT
  local d=$RR3_SC_DIR
  git -C "$d" init -q
  git -C "$d" config user.email selftest@example.invalid
  git -C "$d" config user.name selftest
  mkdir -p "$d/base/os/buildroot"
  printf 'a\n' >"$d/base/os/buildroot/defconfig"
  git -C "$d" add -A
  git -C "$d" commit -qm base
  RR3_SC_BASE="$(git -C "$d" rev-parse HEAD)"
  printf 'b\n' >>"$d/base/os/buildroot/defconfig"
  git -C "$d" add -A
  git -C "$d" commit -qm "改镜像面"
  RR3_SC_HEAD="$(git -C "$d" rev-parse HEAD)"
  RR3_SC_MSG_PLAIN="$d/msg-plain.txt"
  RR3_SC_MSG_FULL="$d/msg-full.txt"
  printf '改镜像面\n' >"$RR3_SC_MSG_PLAIN"
  printf '改镜像面 [buildroot-full]\n' >"$RR3_SC_MSG_FULL"
  printf 'doc\n' >"$d/README.md"
  git -C "$d" add -A
  git -C "$d" commit -qm "只改文档"
  RR3_SC_DOC_HEAD="$(git -C "$d" rev-parse HEAD)"
  mkdir -p "$d/tools/ci/lib"
  printf 'x\n' >"$d/tools/ci/lib/log-digest.sh"
  git -C "$d" add -A
  git -C "$d" commit -qm "改失败归因工具"
  RR3_SC_TOOL_HEAD="$(git -C "$d" rev-parse HEAD)"
  mkdir -p "$d/tools/ci/platform"
  printf 'y\n' >"$d/tools/ci/platform/buildroot-scope.sh"
  git -C "$d" add -A
  git -C "$d" commit -qm "改准入判据自检"
  RR3_SC_SCOPE_HEAD="$(git -C "$d" rev-parse HEAD)"
}

# 自检：临时 git 仓五例（不触网）；任一不符即整体红。
rr3_scope_selftest() {
  local fail=0
  rr3_sc_repo
  # ① 镜像面 + 无标记 → 红并点名；② 有标记 → 放行。
  rr3_sc_case "镜像面漏标记 → 红" 1 image=true br-full-required \
    "$RR3_SC_BASE" "$RR3_SC_HEAD" push refs/heads/dev/hubs-01 "$RR3_SC_MSG_PLAIN" || fail=1
  rr3_sc_case "镜像面带标记 → 放行" 0 image=true "" \
    "$RR3_SC_BASE" "$RR3_SC_HEAD" push refs/heads/dev/hubs-01 "$RR3_SC_MSG_FULL" || fail=1
  # ③ 非镜像面 → image=false；③b 归因工具不在镜像面（批458 收窄的回归钉）。
  rr3_sc_case "非镜像面 → 不要求标记" 0 image=false "" \
    "$RR3_SC_HEAD" "$RR3_SC_DOC_HEAD" push refs/heads/dev/hubs-01 "$RR3_SC_MSG_PLAIN" || fail=1
  rr3_sc_case "归因工具改动 → 不要求标记" 0 image=false "" \
    "$RR3_SC_DOC_HEAD" "$RR3_SC_TOOL_HEAD" push refs/heads/dev/hubs-01 "$RR3_SC_MSG_PLAIN" || fail=1
  # ③c 准入判据脚本自身不在镜像面（批557）：正确性由 gate 的 --self-test 守。
  rr3_sc_case "准入判据改动 → 不要求标记" 0 image=false "" \
    "$RR3_SC_TOOL_HEAD" "$RR3_SC_SCOPE_HEAD" push refs/heads/dev/hubs-01 "$RR3_SC_MSG_PLAIN" || fail=1
  # ④ 无基点 → 按触及处理；⑤ 发布标签免标记。
  rr3_sc_case "无基点 → 按触及处理" 0 image=true "" \
    "" "$RR3_SC_DOC_HEAD" push refs/heads/dev/hubs-01 "$RR3_SC_MSG_PLAIN" || fail=1
  rr3_sc_case "发布标签免标记" 0 image=true "" \
    "$RR3_SC_BASE" "$RR3_SC_HEAD" push refs/tags/v0.0.9 "$RR3_SC_MSG_PLAIN" || fail=1
  return "$fail"
}

main() {
  local base="" head="" event="push" ref="" msg_file="" self=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --base) base="${2:-}"; shift 2 ;;
      --head) head="${2:?--head 缺参数}"; shift 2 ;;
      --event) event="${2:?--event 缺参数}"; shift 2 ;;
      --ref) ref="${2:-}"; shift 2 ;;
      --msg-file) msg_file="${2:?--msg-file 缺参数}"; shift 2 ;;
      --self-test) self=1; shift ;;
      *)
        echo "用法: $0 --base <sha|空> --head <sha> --event <名> --ref <refs/…> --msg-file <文件> | --self-test" >&2
        return 2
        ;;
    esac
  done
  if [ "$self" -eq 1 ]; then
    rr3_scope_selftest
    return $?
  fi
  if [ -z "$msg_file" ] || [ ! -f "$msg_file" ]; then
    echo "ERROR: --msg-file 不可读（提交信息是豁免判据的唯一来源）" >&2
    return 2
  fi
  rr3_scope_decide "$base" "$head" "$event" "$ref" "$msg_file"
}

main "$@"
