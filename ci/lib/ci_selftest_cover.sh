#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 巡检自检的"本地头覆盖"域（批546 从 ci_selftest.sh 按判据拆出，守 500 行硬线）：
# 改动面判据、逐 workflow 覆盖缺口、未推送本地头识别三族。source 引入，不单独执行。
#
# 依赖主脚本与自检入口的全局：rr3_only_docs / rr3_cover_gaps / rr3_push_state
# （被判函数）、repo_root、qlocal、rr3_gaps、st_fail（结果累加）、st_c1..st_c3
# （st_gap_repo 造出的三个头）。编排仍在 ci_selftest.sh 的 self_test：本文件只提供
# 夹具与用例函数，不决定调用顺序（st_gap_cases 必须先于 st_push_cases 跑）。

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
