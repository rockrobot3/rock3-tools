#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 巡检自检的"卡点域"（批572 从 ci_selftest.sh 按判据拆分）：未收口行时长、卡点
# 候选（--stuck 的排除与排序）、在跑作业（--busy-job）与 STUCK 渲染。夹具全落
# 临时目录，不触网。source 引入，不单独执行。
#
# 依赖：verdict_py / busy_py / st_head / st_fail，以及主脚本的 stuck_pick /
# stuck_render（调用时已定义）。

st_age_iso() { # <分钟前> → GitHub 时间戳
  python3 -c 'import datetime,sys
now=datetime.datetime.now(datetime.timezone.utc)
print((now-datetime.timedelta(minutes=int(sys.argv[1]))).strftime("%Y-%m-%dT%H:%M:%SZ"))' "$1"
}

# 未收口行带时长（批572）：零额外请求，时长来自 runs 响应里的 created_at。
st_age_cases() { # <夹具目录>
  local d=$1 out
  printf '{"workflow_runs":[{"id":1,"name":"gate","status":"in_progress","conclusion":null,"head_sha":"%s","created_at":"%s"}]}' \
    "$st_head" "$(st_age_iso 25)" >"$d/age-run.json"
  out=$(python3 "$verdict_py" "$d/age-run.json" "$st_head" 2>&1)
  case "$out" in
    *"已运行 2"[4-6]"m"*) printf 'PASS  self-test/未收口行带已运行时长\n' ;;
    *) printf 'FAIL  self-test/未收口行带已运行时长（实得 "%s"）\n' "$out"; st_fail=1 ;;
  esac
}

# 卡点候选（批572）：--stuck 最久优先；stuck_pick 跳过 platforms（其卡点走 SLOW）。
st_stuck_cases() { # <夹具目录>
  local d=$1 f="$d/stuck-runs.json" first row
  printf '{"workflow_runs":[{"id":1,"name":"gate","status":"in_progress","conclusion":null,"head_sha":"aaaaaaaaaaaaaaaa","created_at":"%s"},{"id":2,"name":"platforms","status":"in_progress","conclusion":null,"head_sha":"bbbbbbbbbbbbbbbb","created_at":"%s"},{"id":3,"name":"hosts","status":"completed","conclusion":"success","head_sha":"cccccccccccccccc","created_at":"%s"}]}' \
    "$(st_age_iso 30)" "$(st_age_iso 40)" "$(st_age_iso 50)" >"$f"
  first=$(python3 "$busy_py" --stuck 20 "$f" 2>/dev/null | head -1 | cut -f1)
  if [ "$first" = platforms ]; then
    printf 'PASS  self-test/卡点清单最久优先\n'
  else
    printf 'FAIL  self-test/卡点清单最久优先（首行 "%s"）\n' "$first"
    st_fail=1
  fi
  row=$(stuck_pick "$f" 20)
  case "$row" in
    gate$'\t'*) printf 'PASS  self-test/卡点候选跳过platforms\n' ;;
    *) printf 'FAIL  self-test/卡点候选跳过platforms（实得 "%s"）\n' "$row"; st_fail=1 ;;
  esac
}

# 在跑作业（批572）：取已运行最久的 in_progress 作业与其中进行中步骤。
st_busy_cases() { # <夹具目录>
  local d=$1 f="$d/busy-jobs.json" out job step pend q age
  printf '{"jobs":[{"name":"host-macos","status":"in_progress","started_at":"%s","steps":[{"name":"checkout","status":"completed"},{"name":"Run cargo test","status":"in_progress","started_at":"%s"}]},{"name":"win","status":"queued"}]}' \
    "$(st_age_iso 30)" "$(st_age_iso 12)" >"$f"
  out=$(python3 "$busy_py" --busy-job "$f" 2>&1)
  job=$(printf '%s' "$out" | cut -d$'\x1f' -f1)
  step=$(printf '%s' "$out" | cut -d$'\x1f' -f2)
  age=$(printf '%s' "$out" | cut -d$'\x1f' -f3)
  pend=$(printf '%s' "$out" | cut -d$'\x1f' -f4)
  q=$(printf '%s' "$out" | cut -d$'\x1f' -f5)
  if [ "$job" = host-macos ] && [ "$step" = "Run cargo test" ] \
    && [ "$pend" = 2 ] && [ "$q" = 1 ] && [ "$age" -ge 10 ] && [ "$age" -le 14 ]; then
    printf 'PASS  self-test/在跑作业点名步骤\n'
  else
    printf 'FAIL  self-test/在跑作业点名步骤（实得 "%s"）\n' "$out"
    st_fail=1
  fi
}

# STUCK 渲染（批572）：有在跑作业 → 点名 job/步骤/时长；全部排队 → 明说容量。
st_render_cases() {
  local out busy
  busy="host-macos"$'\x1f'"Run cargo test"$'\x1f'12$'\x1f'3$'\x1f'1
  out=$(stuck_render gate aaaaaaa 30 "$busy")
  case "$out" in
    *'host-macos'*'Run cargo test'*'已运行 12m'*) printf 'PASS  self-test/卡点渲染在跑步骤\n' ;;
    *) printf 'FAIL  self-test/卡点渲染在跑步骤（实得 "%s"）\n' "$out"; st_fail=1 ;;
  esac
  out=$(stuck_render gate aaaaaaa 30 $'\x1f\x1f-1\x1f2\x1f2')
  case "$out" in
    *'无在跑作业'*'2 个排队'*) printf 'PASS  self-test/卡点渲染排队态\n' ;;
    *) printf 'FAIL  self-test/卡点渲染排队态（实得 "%s"）\n' "$out"; st_fail=1 ;;
  esac
}
