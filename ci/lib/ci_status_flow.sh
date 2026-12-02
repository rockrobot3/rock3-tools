#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 巡检取数/收口助手（批603 自 ci-status.sh 按职责下沉）：补取记忆、文档面判定、
# workflow 触发面、逐 workflow 覆盖缺口与异常退出映射。source 引入，不单独执行。
#
# 依赖主脚本的全局：repo_root、RETRY_TTL、qlocal（参数解析后）、verdict_py、
# PER_PUSH_WORKFLOWS；函数体在调用时才解析这些名字。定义须在参数解析之前
# （`--self-test` 会直接调用它们）。

# 补取记忆（批529）：标记文件 mtime 在 RETRY_TTL 内即"刚复核过、仍无 run"。
# 定义在参数解析之前——`--self-test` 会直接调用它，定义滞后会让自检拿到未定义命令。
rr3_retry_fresh() { # <标记路径>
  [ -f "$1" ] || return 1
  local age
  age=$(python3 -c 'import os,sys,time;print(int(time.time()-os.path.getmtime(sys.argv[1])))' \
    "$1" 2>/dev/null) || return 1
  [ "$age" -lt "$RETRY_TTL" ]
}

# 改动面是否全为文档（批536）：三条 paths-ignore 都钉在 docs/** 与 **.md（工作流
# 审计把这三份的该键钉成同一口径）。只认这两个模式——若某条 workflow 另加了忽略
# 模式，本函数会判"该跑"（保守：宁可多要一条 run，不把覆盖读成绿）。从 stdin 读
# 文件列表；0 = 全是文档。
rr3_only_docs() {
  local f
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    case "$f" in
      docs/*|*.md) ;;
      *) return 1 ;;
    esac
  done
  return 0
}

# workflow 的 paths 白名单是否被改动触达（批548）：路径真值只读 workflow 文件的
# `on.push.paths`，不维护第二份名单（改名/增删自动跟随，与 SCHEDULED 同法）。0 =
# 触达或不可判（fail-closed：宁可要求一条 run，不把覆盖读成绿）；1 = 确定不触达。
rr3_touch_wf() { # <workflow.yml> <from> <to>
  local wf=$1 from=$2 to=$3 files pf rc
  # core.quotepath=false：默认 git 会给非 ASCII 路径加引号并转义（"docs/…\346…"），
  # 下游按 docs/* 判文档会失配——中文文档被当成代码（批565 真跑抓到）。
  files=$(git -C "$repo_root" -c core.quotepath=false diff --name-only "$from" "$to" 2>/dev/null) || return 0
  [ -n "$files" ] || return 1
  pf=$(mktemp "${TMPDIR:-/tmp}/rr3-wfpaths.XXXXXX") || return 0
  if ! python3 - "$wf" >"$pf" <<'PY'
import re, sys
pats = []
inside = False
with open(sys.argv[1], encoding="utf-8") as f:
    for line in f:
        s = line.rstrip("\n")
        if re.match(r"^\s{4}paths:\s*$", s):
            inside = True
            continue
        if not inside:
            continue
        m = re.match(r'^\s{6}-\s+"?([^"#]+?)"?\s*$', s)
        if m:
            pats.append(m.group(1).strip())
            continue
        if not s.strip() or s.lstrip().startswith("#"):
            continue
        if not re.match(r"^\s{6,}", s):
            break
print("\n".join(pats))
PY
  then
    rm -f "$pf"
    return 0
  fi
  # 空模式集 = 没有 paths 过滤（每次推送都该跑）→ 需要覆盖。
  if [ ! -s "$pf" ]; then
    rm -f "$pf"
    return 0
  fi
  printf '%s\n' "$files" | python3 -c '
import fnmatch, sys
pats = [l.strip() for l in open(sys.argv[1], encoding="utf-8") if l.strip()]
files = [l.strip() for l in sys.stdin if l.strip()]
sys.exit(0 if any(fnmatch.fnmatchcase(f, p) for f in files for p in pats) else 1)
' "$pf"
  rc=$?
  rm -f "$pf"
  return "$rc"
}

# 逐 workflow 的本地头覆盖缺口（批536）：最新 run 不在本地头时，只有"自该头到本地头
# 的改动全被 paths-ignore 覆盖"才算缺席合法。gate 无过滤、永远该跑；三条带过滤的以
# docs/** 与 **.md 为界（见 rr3_only_docs）；buildroot 是 paths 白名单（批548），以
# 改动是否触达其触发面为界（见 rr3_touch_wf）。缺口名写入 rr3_gaps（空格分隔）。
# 返回 0 = 无缺口。为什么逐条而不是数"本地头共有几条 run"：索引按 workflow 分别
# 滞后，实测同一次推送里 hosts 已落本地头、gate/integration/platforms 仍停在旧头；
# 总数非零会把这种半覆盖读成覆盖（旧 rc=0 的假绿窗口就在这里）。仓外/无本地头时
# 不作判（返回 0），保持原口径。定义在参数解析之前：自检要直接调它（造真 git 仓）。
rr3_cover_gaps() { # <merged.json>
  local merged=$1 w h files
  rr3_gaps=""
  [ -n "$qlocal" ] || return 0
  for w in $PER_PUSH_WORKFLOWS; do
    h=$(python3 "$verdict_py" --latest-head "$w" "$merged" 2>/dev/null || echo x)
    [ "$h" = "$qlocal" ] && continue
    if [ -z "$h" ] || [ "$h" = "x" ] \
      || ! git -C "$repo_root" merge-base --is-ancestor "$h" "$qlocal" 2>/dev/null; then
      rr3_gaps="$rr3_gaps $w"
      continue
    fi
    files=$(git -C "$repo_root" -c core.quotepath=false diff --name-only "$h" "$qlocal" 2>/dev/null) || {
      rr3_gaps="$rr3_gaps $w"
      continue
    }
    if [ "$w" = gate ] || ! printf '%s\n' "$files" | rr3_only_docs; then
      rr3_gaps="$rr3_gaps $w"
    fi
  done
  # buildroot（批548）：paths 白名单触发面，缺席是否合法要按 diff 是否触达其
  # paths 判，不能套 docs 口径。最新 run 在旧头且改动触达 = 该跑未跑，记缺口；
  # 窗口/逐拍补取里都没有 buildroot 记录时不判（该分支从未有过 buildroot run；
  # 取数面由 GATE_WORKFLOWS 逐拍补取，缺席只可能是响应里真没有）。
  h=$(python3 "$verdict_py" --latest-head buildroot "$merged" 2>/dev/null || echo x)
  if [ "$h" != "$qlocal" ] && [ -n "$h" ] && [ "$h" != "x" ] \
    && git -C "$repo_root" merge-base --is-ancestor "$h" "$qlocal" 2>/dev/null \
    && rr3_touch_wf "$repo_root/.github/workflows/buildroot.yml" "$h" "$qlocal"; then
    rr3_gaps="$rr3_gaps buildroot"
  fi
  [ -z "$rr3_gaps" ]
}

# 异常退出映射（批542）：巡检的 rc=1 只该表示"确证红"。脚本自身崩掉（`set -u`
# 报未绑定变量、子命令异常等）也会以 1 退出——那会被读成漂红、误导归因（批537
# 的 hdr 遮蔽实测过一次）。判据：收口标志未置位且原码为 1 → 2（未定）；其余原码
# 原样。纯函数，自检直接调。
rr3_exit_code() { # <收口标志 0/1> <原退出码>
  if [ "$1" -eq 0 ] && [ "$2" -eq 1 ]; then
    printf 2
  else
    printf '%s' "$2"
  fi
}

# EXIT/INT/TERM 统一收尾：清临时目录 → 必要时把异常 1 映射为未定 → 以映射码退出。
rr3_on_exit() {
  local rc=$? mapped
  [ -n "${tmpd:-}" ] && rm -rf "$tmpd"
  mapped=$(rr3_exit_code "${rr3_ok:-0}" "$rc")
  if [ "$mapped" != "$rc" ]; then
    printf 'ci-status: 巡检脚本异常退出（原码 %s 不是判据结论），按未定计——原因见上方 stderr\n' "$rc" >&2
  fi
  exit "$mapped"
}
