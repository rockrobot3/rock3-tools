#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ci-status 自检面（批482 从巡检主脚本下沉）：夹具全部落临时目录，不触网。
# source 引入，不单独执行。
#
# 依赖主脚本的全局：verdict_py、sched_py、repo_root，以及主脚本定义的
# red_jobs_render（st_jobs_cases 的渲染用例在调用时已定义）。
# 自检计数不写死：条数以输出为准（夹具增删只改本文件）。

# EXIT trap 在进程退出时跑，函数局部变量已出栈（set -u 下报 unbound）——用全局。
ST_DIR=""
st_cleanup() {
  [ -n "$ST_DIR" ] && rm -rf "$ST_DIR"
  return 0
}

# 自检：判据的四条退出码各一例，喂 JSON 夹具、不触网（网络面只做取数，不进判据）。
# 旧头 pending 一例是本批病形的回归钉：它曾经被判 0。
st_case() { # 名称 期望码 夹具
  local rc=0
  python3 "$verdict_py" "$3" "$st_head" >/dev/null 2>&1 || rc=$?
  if [ "$rc" -eq "$2" ]; then
    printf 'PASS  self-test/%s（退出码 %d）\n' "$1" "$rc"
  else
    printf 'FAIL  self-test/%s（期望 %d 实得 %d）\n' "$1" "$2" "$rc"
    st_fail=1
  fi
}

st_classify() { # 名称 期望码 夹具（红 run 的作业响应分类，批471）
  local rc=0 out
  out=$(python3 "$verdict_py" --classify "$3" 2>&1) || rc=$?
  if [ "$rc" -eq "$2" ]; then
    printf 'PASS  self-test/%s（退出码 %d）\n' "$1" "$rc"
  else
    printf 'FAIL  self-test/%s（期望 %d 实得 %d：%s）\n' "$1" "$2" "$rc" "$out"
    st_fail=1
  fi
}

st_chip() { # 名称 期望码 夹具（五芯片具名腿覆盖，批479）
  local rc=0 out
  out=$(python3 "$verdict_py" --chip-legs "$3" 2>&1) || rc=$?
  if [ "$rc" -eq "$2" ]; then
    printf 'PASS  self-test/%s（退出码 %d）\n' "$1" "$rc"
  else
    printf 'FAIL  self-test/%s（期望 %d 实得 %d：%s）\n' "$1" "$2" "$rc" "$(printf '%s' "$out" | tr '\n' '|')"
    st_fail=1
  fi
}

st_rate() { # 名称 期望子串 响应头夹具（限额余量解析，批484）
  local out
  out=$(rate_note "$3")
  case "$out" in
    *"$2"*) printf 'PASS  self-test/%s\n' "$1" ;;
    *) printf 'FAIL  self-test/%s（实得 "%s"）\n' "$1" "$out"; st_fail=1 ;;
  esac
}

st_slow() { # 名称 期望子串|- 夹具（最慢作业耗时，批486；"-" = 期望无输出）
  local out
  out=$(python3 "$verdict_py" --slow-job "$3" 2>&1)
  if [ "$2" = "-" ]; then
    if [ -z "$out" ]; then
      printf 'PASS  self-test/%s\n' "$1"
    else
      printf 'FAIL  self-test/%s（期望空，实得 "%s"）\n' "$1" "$out"
      st_fail=1
    fi
    return 0
  fi
  case "$out" in
    *"$2"*) printf 'PASS  self-test/%s\n' "$1" ;;
    *) printf 'FAIL  self-test/%s（实得 "%s"）\n' "$1" "$out"; st_fail=1 ;;
  esac
}

# 未收口标记的反例面（批526）：全收口的夹具不得带"未收口"字样。
st_slow_not() { # 名称 不应出现的子串 夹具
  local out
  out=$(python3 "$verdict_py" --slow-job "$3" 2>&1)
  case "$out" in
    *"$2"*) printf 'FAIL  self-test/%s（不该出现 "%s"：%s）\n' "$1" "$2" "$out"; st_fail=1 ;;
    *) printf 'PASS  self-test/%s\n' "$1" ;;
  esac
}

# 最新 run 状态（批530）：未收口 + 零作业 与 真缺腿 的分界靠它。
st_status() { # 名称 workflow 期望 夹具
  local out
  out=$(python3 "$verdict_py" --latest-status "$2" "$4" 2>&1)
  if [ "$out" = "$3" ]; then
    printf 'PASS  self-test/%s\n' "$1"
  else
    printf 'FAIL  self-test/%s（期望 %s，实得 "%s"）\n' "$1" "$3" "$out"
    st_fail=1
  fi
}

# 未收口状态注记（批534）：queued 必须点名"runner 未分配"；in_progress 不刷这行字
# （在跑看 SLOW，排队看容量，两种卡法不同形）。"-" = 期望输出里没有排队注记。
st_verdict_note() { # 名称 期望子串|- 夹具
  local out
  out=$(python3 "$verdict_py" "$3" "$st_head" 2>&1)
  if [ "$2" = "-" ]; then
    case "$out" in
      *queued*) printf 'FAIL  self-test/%s（不该出现排队注记：%s）\n' "$1" "$out"; st_fail=1 ;;
      *) printf 'PASS  self-test/%s\n' "$1" ;;
    esac
    return 0
  fi
  case "$out" in
    *"$2"*) printf 'PASS  self-test/%s\n' "$1" ;;
    *) printf 'FAIL  self-test/%s（实得 "%s"）\n' "$1" "$out"; st_fail=1 ;;
  esac
}

# 最新 run 的 head（批536）：逐 workflow 判"本地头有没有留下 run"，取代数总数——
# 索引按 workflow 分别滞后，总数非零会把半覆盖读成覆盖。
st_latest_head() { # 名称 workflow 期望 夹具
  local out
  out=$(python3 "$verdict_py" --latest-head "$2" "$4" 2>&1)
  if [ "$out" = "$3" ]; then
    printf 'PASS  self-test/%s\n' "$1"
  else
    printf 'FAIL  self-test/%s（期望 %s，实得 "%s"）\n' "$1" "$3" "$out"
    st_fail=1
  fi
}

# 改动面判据（批536）：docs/** 与 *.md 全忽略 = 该 workflow 缺席合法；任一非文档
# 文件 = 它该跑。方向保守：多出来的忽略模式会让本判据要求"该跑"（不假绿）。
st_cover_cases() { # <夹具目录>
  local d=$1
  printf 'docs/a.md\nREADME.md\n' >"$d/files-docs.txt"
  printf 'docs/a.md\nbase/runtime/rrd/src/cli.rs\n' >"$d/files-code.txt"
  if rr3_only_docs <"$d/files-docs.txt"; then
    printf 'PASS  self-test/纯文档改动缺席合法\n'
  else
    printf 'FAIL  self-test/纯文档改动缺席合法（非文档判定）\n'
    st_fail=1
  fi
  if rr3_only_docs <"$d/files-code.txt"; then
    printf 'FAIL  self-test/非文档改动要求该腿有 run（被判成纯文档）\n'
    st_fail=1
  else
    printf 'PASS  self-test/非文档改动要求该腿有 run\n'
  fi
}

# 覆盖缺口用的真 git 仓（批536）：c1 文档、c2 代码、c3 文档。三个头写进全局
# st_c1/st_c2/st_c3——用例要按"停在哪个头"造三种组合。
st_gap_repo() { # <目录>
  local repo="$1/gitrepo"
  repo_root="$repo"
  git init -q "$repo"
  git -C "$repo" config user.email gate@test
  git -C "$repo" config user.name gate
  printf 'doc\n' >"$repo/a.md"
  git -C "$repo" add . && git -C "$repo" commit -qm one
  st_c1=$(git -C "$repo" rev-parse HEAD)
  printf 'code\n' >"$repo/x.rs"
  git -C "$repo" add . && git -C "$repo" commit -qm two
  st_c2=$(git -C "$repo" rev-parse HEAD)
  printf 'doc2\n' >"$repo/b.md"
  git -C "$repo" add . && git -C "$repo" commit -qm three
  st_c3=$(git -C "$repo" rev-parse HEAD)
}

# 逐 workflow 覆盖缺口（批536）：真 git 仓上验三种组合——纯文档跨过旧头不算缺口、
# 跨过代码提交必须点名、无过滤的 gate 停在旧头必报缺口（paths-ignore 不适用于它）。
st_gap_json() { # <文件> <gate 头> <其余三腿头>
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s"},{"name":"hosts","status":"completed","conclusion":"success","head_sha":"%s"},{"name":"integration","status":"completed","conclusion":"success","head_sha":"%s"},{"name":"platforms","status":"completed","conclusion":"success","head_sha":"%s"}]}' \
    "$2" "$3" "$3" "$3" >"$1"
}

st_gap_cases() { # <夹具目录>
  local d=$1
  st_gap_repo "$d"
  qlocal=$st_c3
  st_gap_json "$d/runs-gap-docs.json" "$st_c3" "$st_c2"
  if rr3_cover_gaps "$d/runs-gap-docs.json"; then
    printf 'PASS  self-test/纯文档跨过旧头不算缺口\n'
  else
    printf 'FAIL  self-test/纯文档跨过旧头不算缺口（实得缺口：%s）\n' "${rr3_gaps# }"
    st_fail=1
  fi
  st_gap_json "$d/runs-gap-code.json" "$st_c3" "$st_c1"
  if rr3_cover_gaps "$d/runs-gap-code.json"; then
    printf 'FAIL  self-test/跨过代码提交报缺口（被判成无缺口）\n'
    st_fail=1
  elif [ "${rr3_gaps# }" = "hosts integration platforms" ]; then
    printf 'PASS  self-test/跨过代码提交报缺口\n'
  else
    printf 'FAIL  self-test/跨过代码提交报缺口（实得缺口：%s）\n' "${rr3_gaps# }"
    st_fail=1
  fi
  st_gap_json "$d/runs-gap-gate.json" "$st_c2" "$st_c2"
  if rr3_cover_gaps "$d/runs-gap-gate.json"; then
    printf 'FAIL  self-test/无过滤的gate停旧头必报缺口（被判成无缺口）\n'
    st_fail=1
  elif [ "${rr3_gaps# }" = "gate" ]; then
    printf 'PASS  self-test/无过滤的gate停旧头必报缺口\n'
  else
    printf 'FAIL  self-test/无过滤的gate停旧头必报缺口（实得缺口：%s）\n' "${rr3_gaps# }"
    st_fail=1
  fi
}

# 未推送识别（批545）：跟踪引用在旧头 = ahead、同头 = pushed、无引用 = unknown。
st_push_cases() { # 复用 st_gap_repo 的仓与头
  local repo="$repo_root" got
  git -C "$repo" update-ref refs/remotes/test/dev "$st_c2"
  got=$(rr3_push_state "$st_c3" dev)
  if [ "${got%%:*}" = ahead ] && [ "${got#*:}" = "$st_c2" ]; then
    printf 'PASS  self-test/本地头领先远端判未推送\n'
  else
    printf 'FAIL  self-test/本地头领先远端判未推送（%s）\n' "$got"
    st_fail=1
  fi
  git -C "$repo" update-ref refs/remotes/test/dev "$st_c3"
  got=$(rr3_push_state "$st_c3" dev)
  if [ "${got%%:*}" = pushed ]; then
    printf 'PASS  self-test/跟踪引用同头判已推送\n'
  else
    printf 'FAIL  self-test/跟踪引用同头判已推送（%s）\n' "$got"
    st_fail=1
  fi
  git -C "$repo" update-ref -d refs/remotes/test/dev
  got=$(rr3_push_state "$st_c3" dev)
  if [ "${got%%:*}" = unknown ]; then
    printf 'PASS  self-test/无跟踪引用判未知\n'
  else
    printf 'FAIL  self-test/无跟踪引用判未知（%s）\n' "$got"
    st_fail=1
  fi
}

# 自检夹具与用例按判据面分组（每函数 <50 行）：verdict 结论面、作业/分类面、
# 五芯片覆盖面各自独立，加例只动一处，不把编排函数撑成百行。
st_verdict_cases() { # <夹具目录>
  local d=$1
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"},{"name":"platforms","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"}]}' \
    "$st_head" "$st_head" >"$d/green.json"
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"},{"name":"platforms","status":"in_progress","conclusion":null,"head_sha":"000000000000","created_at":"2026-01-01T00:00:00Z"}]}' \
    "$st_head" >"$d/old-pending.json"
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"failure","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"},{"name":"platforms","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"}]}' \
    "$st_head" "$st_head" >"$d/red.json"
  # 取消面（批424）：本地头最新一条被取消 = 没人验证过，必须报未定；旧头的取消
  # 不影响本地头结论（由更新的 run 覆盖）。
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"},{"name":"platforms","status":"completed","conclusion":"cancelled","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"}]}' \
    "$st_head" "$st_head" >"$d/cancel-head.json"
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"},{"name":"platforms","status":"completed","conclusion":"cancelled","head_sha":"000000000000","created_at":"2026-01-01T00:00:00Z"}]}' \
    "$st_head" >"$d/cancel-old.json"
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"000000000000","created_at":"2026-01-02T00:00:00Z"}]}' >"$d/no-head.json"
  st_case 全绿过 0 "$d/green.json"
  st_case 旧头仍在跑报未定 2 "$d/old-pending.json"
  st_case 任一红 1 "$d/red.json"
  st_case 本地头被取消报未定 2 "$d/cancel-head.json"
  st_case 旧头取消不误报 0 "$d/cancel-old.json"
  st_case 本地头无run报未定 2 "$d/no-head.json"
  st_latest_head 最新run头可读 platforms "$st_head" "$d/green.json"
  st_latest_head 无该workflow回空 buildroot "" "$d/green.json"
  st_status 最新状态完成 platforms completed "$d/green.json"
  st_status 在跑状态 platforms in_progress "$d/old-pending.json"
  # 合并模式回归钉（批399）：gate 绿 + buildroot 红两文件合并后必须仍判红——
  # 这正是"逐 workflow 取最新"要保住的跨 workflow 覆盖（单请求窗口曾把长跑丢掉）。
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"}]}' \
    "$st_head" >"$d/m-gate.json"
  printf '{"workflow_runs":[{"name":"buildroot","status":"completed","conclusion":"failure","head_sha":"%s","created_at":"2026-01-01T00:00:00Z"}]}' \
    "$st_head" >"$d/m-br.json"
  if python3 "$verdict_py" --merge "$d/m-gate.json" "$d/m-br.json" >"$d/merged.json" 2>/dev/null; then
    st_case 合并后跨workflow仍判红 1 "$d/merged.json"
  else
    printf 'FAIL  self-test/合并后跨workflow仍判红（--merge 失败）\n'
    st_fail=1
  fi
  # 清单自洽（批400）：WORKFLOWS 是取数面，漏列某条流水线即对它静默失明。
  # 以仓内 .github/workflows/*.yml 为真值做集合相等（多列/漏列都红，fail-closed）。
  st_list_check
}

# 未收口状态注记（批534）：queued 与 in_progress 都计未定，但行上必须能分开——
# 前者等 runner 容量，后者在跑（耗时看 SLOW）。
st_pending_cases() { # <夹具目录>
  local d=$1
  printf '{"workflow_runs":[{"name":"gate","status":"completed","conclusion":"success","head_sha":"%s","created_at":"2026-01-02T00:00:00Z"},{"name":"platforms","status":"queued","conclusion":null,"head_sha":"%s","created_at":"2026-01-02T00:00:00Z"}]}' \
    "$st_head" "$st_head" >"$d/run-queued.json"
  st_verdict_note queued点名runner未分配 "（queued：尚未分配 runner）" "$d/run-queued.json"
  st_verdict_note 在跑不刷排队注记 - "$d/old-pending.json"
}

# 作业级点名判据（批440，批466 补取消作业）：红作业与失败步骤、绿作业不误报、
# 取消作业必须点名（runner 未获取时 steps 为空，不能被当成"列表尚未更新"）。
st_jobs_cases() { # <夹具目录>
  local d=$1
  printf '{"jobs":[{"name":"conventions","conclusion":"failure","steps":[{"name":"规约门禁检查","conclusion":"failure"},{"name":"lint","conclusion":"success"}]},{"name":"scripts","conclusion":"success","steps":[]},{"name":"host-macos","conclusion":"cancelled","steps":[]}]}' \
    >"$d/jobs-red.json"
  local red_runs red_jobs render
  red_runs=$(python3 "$verdict_py" --red-runs "$d/red.json" 2>/dev/null)
  case "$red_runs" in
    *gate*) printf 'PASS  self-test/红 run 清单点名\n' ;;
    *) printf 'FAIL  self-test/红 run 清单点名（实得 "%s"）\n' "$red_runs"; st_fail=1 ;;
  esac
  red_jobs=$(python3 "$verdict_py" --red-jobs "$d/jobs-red.json" 2>/dev/null)
  case "$red_jobs" in
    *conventions*规约门禁检查*) printf 'PASS  self-test/红作业与失败步骤点名\n' ;;
    *) printf 'FAIL  self-test/红作业与失败步骤点名（实得 "%s"）\n' "$red_jobs"; st_fail=1 ;;
  esac
  case "$red_jobs" in
    *scripts*) printf 'FAIL  self-test/绿作业被误报\n'; st_fail=1 ;;
    *) printf 'PASS  self-test/绿作业不误报\n' ;;
  esac
  case "$red_jobs" in
    *host-macos*cancelled*) printf 'PASS  self-test/取消作业点名并标因\n' ;;
    *) printf 'FAIL  self-test/取消作业点名（实得 "%s"）\n' "$red_jobs"; st_fail=1 ;;
  esac
  render=$(red_jobs_render platforms "$st_head" "$d/jobs-red.json")
  case "$render" in
    *"conventions"*"失败步骤 规约门禁检查"*"host-macos 被取消"*)
      printf 'PASS  self-test/作业点名渲染（红步骤 + 取消标因）\n' ;;
    *) printf 'FAIL  self-test/作业点名渲染（实得 "%s"）\n' "$render"; st_fail=1 ;;
  esac
  # 红 run 分类（批471）：有失败作业 → 真红 0；仅取消 → 覆盖未发生（2）；
  # 全绿作业 → 无可判作业（1）。把"外部取消"从红里摘出来，但仍不是绿。
  printf '{"jobs":[{"name":"host-macos","conclusion":"cancelled","steps":[]},{"name":"gate","conclusion":"success","steps":[]}]}' \
    >"$d/jobs-cancel.json"
  printf '{"jobs":[{"name":"gate","conclusion":"success","steps":[]}]}' \
    >"$d/jobs-clean.json"
  st_classify 红run有失败作业判红 0 "$d/jobs-red.json"
  st_classify 仅取消作业判未定 2 "$d/jobs-cancel.json"
  st_classify 全绿作业判无可判 1 "$d/jobs-clean.json"
}

# 五芯片具名腿（批479）：五条齐 → 0；缺一条 → 2 并点名。run 绿只证明跑过的都绿。
# 腿在列表里但 skipped（job 级 `if:` 为假）与腿不在列表同等看待：都是没执行。
st_chips_cases() { # <夹具目录>
  local d=$1
  printf '{"jobs":[{"name":"cross / 英特尔 / AMD（x86_64）"},{"name":"cross / 瑞芯微（RK3566/RK3588）"},{"name":"cross / 进迭时空（SpacemiT K1/K3）"},{"name":"esp32-gates / ESP32（classic）"},{"name":"esp32-gates / ESP32-S3"},{"name":"host-macos"}]}' \
    >"$d/jobs-chips.json"
  printf '{"jobs":[{"name":"cross / 英特尔 / AMD（x86_64）"},{"name":"cross / 瑞芯微（RK3566/RK3588）"},{"name":"esp32-gates / ESP32（classic）"},{"name":"esp32-gates / ESP32-S3"}]}' \
    >"$d/jobs-chips-miss.json"
  printf '{"jobs":[{"name":"cross / 英特尔 / AMD（x86_64）","conclusion":"success"},{"name":"cross / 瑞芯微（RK3566/RK3588）","conclusion":"success"},{"name":"cross / 进迭时空（SpacemiT K1/K3）","conclusion":"skipped"},{"name":"esp32-gates / ESP32（classic）","conclusion":"success"},{"name":"esp32-gates / ESP32-S3","conclusion":"success"}]}' \
    >"$d/jobs-chips-skip.json"
  st_chip 五芯片具名腿齐 0 "$d/jobs-chips.json"
  st_chip 五芯片缺一条判未定 2 "$d/jobs-chips-miss.json"
  st_chip 五芯片腿被条件跳过判未定 2 "$d/jobs-chips-skip.json"
}

self_test() {
  local d
  d=$(mktemp -d)
  ST_DIR="$d"
  trap st_cleanup EXIT
  st_fail=0
  st_head=0123456789ab
  st_verdict_cases "$d"
  st_pending_cases "$d"
  st_cover_cases "$d"
  st_gap_cases "$d"
  st_push_cases
  st_jobs_cases "$d"
  st_chips_cases "$d"
  st_rate_cases "$d"
  st_retry_cases "$d"
  st_exit_cases
  st_fetch_soft_cases "$d"
  st_slow_cases "$d"
  # 周程活性判据自检（批421）：只喂夹具、不触网。
  python3 "$sched_py" --self-test || st_fail=1
  [ "$st_fail" -eq 0 ] || return 3
  return 0
}

# 限额余量（批484）：头里可读 → 打印数值；头缺失 → 明说未知（不能静默当满额）。
st_rate_cases() { # <夹具目录>
  local d=$1
  printf 'HTTP/2 200\r\nx-ratelimit-remaining: 47\r\n' >"$d/hdr-ok.txt"
  printf 'HTTP/2 200\r\n' >"$d/hdr-none.txt"
  st_rate 限额余量可读 47 "$d/hdr-ok.txt"
  st_rate 限额余量缺失明说未知 未知 "$d/hdr-none.txt"
}

# 补取记忆（批529）：新建标记=新鲜（TTL 内不再复核）；mtime 拨到 TTL 外=过期。
# 直接调主脚本里的 `rr3_retry_fresh`（真实函数，不触网）——省限额的那条路也要有判据。
st_retry_cases() { # <夹具目录>
  local d=$1 f="$d/retry-mark" old="$d/retry-old"
  : >"$f"
  if rr3_retry_fresh "$f"; then
    printf 'PASS  self-test/补取记忆新鲜\n'
  else
    printf 'FAIL  self-test/补取记忆新鲜（刚复核过的标记必须挡住重复请求）\n'
    st_fail=1
  fi
  : >"$old"
  touch -t 200001010000 "$old" 2>/dev/null \
    || python3 -c 'import os,sys;os.utime(sys.argv[1],(0,0))' "$old"
  if rr3_retry_fresh "$old"; then
    printf 'FAIL  self-test/补取记忆过期（TTL 外的标记必须允许再复核）\n'
    st_fail=1
  else
    printf 'PASS  self-test/补取记忆过期\n'
  fi
}

# 异常退出映射（批542）：巡检 rc=1 只该是"确证红"；脚本自身崩溃的 1 必须按未定。
st_exit_map() { # 名称 收口标志 原码 期望
  local got
  got=$(rr3_exit_code "$2" "$3")
  if [ "$got" = "$4" ]; then
    printf 'PASS  self-test/%s\n' "$1"
  else
    printf 'FAIL  self-test/%s（期望 %s 实得 "%s"）\n' "$1" "$4" "$got"
    st_fail=1
  fi
}

st_exit_cases() {
  st_exit_map 异常退出1按未定 0 1 2
  st_exit_map 判据红保持红 1 1 1
  st_exit_map 正常绿保持绿 1 0 0
  st_exit_map 未定2原样 0 2 2
}

# 软取数失败原因（批544）：假 curl 退 23，rr3_fetch_err 必须带 curl rc；调用方
# 把它带进 RED-JOB/CHIPS 行，红时也能分清限流、网络与响应形状。
st_fetch_soft_cases() { # <夹具目录>
  local d=$1 bin="$d/bin" old="$PATH"
  mkdir -p "$bin"
  printf '#!/bin/sh\nexit 23\n' >"$bin/curl"
  chmod +x "$bin/curl"
  hdr=(-H x)
  PATH="$bin:$PATH"
  if fetch_json_soft https://example.invalid "$d/out.json"; then
    printf 'FAIL  self-test/软取数失败返回非零\n'
    st_fail=1
  elif [ "$rr3_fetch_err" = "curl rc=23" ]; then
    printf 'PASS  self-test/软取数失败原因可读\n'
  else
    printf 'FAIL  self-test/软取数失败原因可读（实得 "%s"）\n' "$rr3_fetch_err"
    st_fail=1
  fi
  PATH="$old"
}

# 最慢腿耗时（批486）：起止齐全的取最长；在跑（缺 completed_at）不参与——否则
# 一个 in_progress 作业会被算成"0 分钟"而把真慢腿压掉。
st_slow_cases() { # <夹具目录>
  local d=$1
  printf '{"jobs":[{"name":"fast","started_at":"2026-01-02T00:00:00Z","completed_at":"2026-01-02T00:02:00Z"},{"name":"esp32-gates / ESP32（classic）","started_at":"2026-01-02T00:00:00Z","completed_at":"2026-01-02T00:18:06Z"},{"name":"still-running","started_at":"2026-01-02T00:00:00Z","completed_at":null}]}' \
    >"$d/jobs-slow.json"
  printf '{"jobs":[{"name":"still-running","started_at":"2026-01-02T00:00:00Z","completed_at":null}]}' \
    >"$d/jobs-slow-none.json"
  printf '{"jobs":[{"name":"only","started_at":"2026-01-02T00:00:00Z","completed_at":"2026-01-02T00:01:30Z"}]}' \
    >"$d/jobs-slow-done.json"
  # 截断形状（批532）：4 个未完成时只列前三个 + "等"，不得再重复写总数。
  printf '{"jobs":[{"name":"p1","started_at":"2026-01-02T00:00:00Z","completed_at":null},{"name":"p2","started_at":"2026-01-02T00:00:00Z","completed_at":null},{"name":"p3","started_at":"2026-01-02T00:00:00Z","completed_at":null},{"name":"p4","started_at":"2026-01-02T00:00:00Z","completed_at":null},{"name":"done","started_at":"2026-01-02T00:00:00Z","completed_at":"2026-01-02T00:01:00Z"}]}' \
    >"$d/jobs-slow-many.json"
  # 排队 vs 慢编译（批534）：未完成里 queued 的个数单列；已收口但无起止的 skipped
  # 作业没有执行，不算"未完成"（旧实现按缺 completed_at 会把它列进去）。
  printf '{"jobs":[{"name":"done","status":"completed","started_at":"2026-01-02T00:00:00Z","completed_at":"2026-01-02T00:01:30Z"},{"name":"waiting-runner","status":"queued"}]}' \
    >"$d/jobs-slow-queued.json"
  printf '{"jobs":[{"name":"done","status":"completed","started_at":"2026-01-02T00:00:00Z","completed_at":"2026-01-02T00:01:30Z"},{"name":"skip-me","status":"completed","conclusion":"skipped"}]}' \
    >"$d/jobs-slow-skip.json"
  st_slow 最慢腿取最长 18.1 "$d/jobs-slow.json"
  st_slow 在跑作业不参与 - "$d/jobs-slow-none.json"
  st_slow 未收口标记 未收口 "$d/jobs-slow.json"
  st_slow 未收口点名 still-running "$d/jobs-slow.json"
  st_slow 未收口截断点名 "p3 等" "$d/jobs-slow-many.json"
  st_slow 未完成单列排队数 "仍在排队" "$d/jobs-slow-queued.json"
  st_slow_not 截断不重复计数 "等 4 个" "$d/jobs-slow-many.json"
  st_slow_not 已收口无标记 未收口 "$d/jobs-slow-done.json"
  st_slow_not 跳过作业不算未完成 未完成 "$d/jobs-slow-skip.json"
}

# 巡检清单与仓内 workflow 文件的集合比对（self_test 的一例，不触网）。
st_list_check() {
  local on_disk listed
  on_disk=$(cd "$repo_root" && for f in .github/workflows/*.yml; do basename "$f"; done | sort)
  listed=$(printf '%s\n' $WORKFLOWS | sort)
  if [ "$on_disk" = "$listed" ]; then
    printf 'PASS  self-test/巡检清单与仓内 workflow 一致\n'
    return 0
  fi
  printf 'FAIL  self-test/巡检清单失配（WORKFLOWS 漏列或多列）\n'
  printf '  仓内: %s\n  清单: %s\n' \
    "$(printf '%s' "$on_disk" | tr '\n' ' ')" "$(printf '%s' "$listed" | tr '\n' ' ')"
  st_fail=1
  return 1
}
