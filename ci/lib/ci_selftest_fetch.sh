#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 巡检自检的"取数域"（批564 从 ci_selftest.sh 按职责拆出，守 500 行硬线）：
# 限额余量与重置时刻、软取数失败原因、硬取数限流归因、runs 响应形状四族。
# source 引入，不单独执行。
#
# 依赖：rate_note / rr3_reset_at / fetch_json / fetch_json_soft / fetch_runs_soft
# 与被判函数 rr3_runs_ok（均在 lib/ci_fetch.sh），以及自检入口的 st_fail 累加标志。

st_rate() { # 名称 期望子串 响应头夹具（限额余量解析，批484）
  local out
  out=$(rate_note "$3")
  case "$out" in
    *"$2"*) printf 'PASS  self-test/%s\n' "$1" ;;
    *) printf 'FAIL  self-test/%s（实得 "%s"）\n' "$1" "$out"; st_fail=1 ;;
  esac
}

# 限额余量（批484）：头里可读 → 打印数值；头缺失 → 明说未知（不能静默当满额）。
# 接近限额时重置时刻取响应头真值（批560）：有 reset 即打印，无则退回整点提示。
st_rate_cases() { # <夹具目录>
  local d=$1
  printf 'HTTP/2 200\r\nx-ratelimit-remaining: 47\r\n' >"$d/hdr-ok.txt"
  printf 'HTTP/2 200\r\n' >"$d/hdr-none.txt"
  printf 'HTTP/2 200\r\nx-ratelimit-remaining: 3\r\nx-ratelimit-reset: 1764741600\r\n' \
    >"$d/hdr-low.txt"
  st_rate 限额余量可读 47 "$d/hdr-ok.txt"
  st_rate 限额余量缺失明说未知 未知 "$d/hdr-none.txt"
  st_rate 接近限额给重置时刻 下一次重置 "$d/hdr-low.txt"
}

# 形状校验（批661）：annotations 是裸数组、jobs 是对象含 jobs 数组；错配与错误体
# 都拒。旧实现只认 jobs 形状，真实注解数组被报 "json"（自检 mock 取数层掩盖）。
st_json_shape_cases() { # <夹具目录>
  local d=$1 ok=1
  printf '[{"title":"t","message":"m"}]' >"$d/ann-ok.json"
  printf '{"total_count":0,"jobs":[]}' >"$d/jobs-ok.json"
  printf '{"message":"Not Found"}' >"$d/err-body.json"
  rr3_json_shape "$d/ann-ok.json" array || ok=0
  rr3_json_shape "$d/jobs-ok.json" jobs || ok=0
  if rr3_json_shape "$d/err-body.json" array; then ok=0; fi
  if rr3_json_shape "$d/ann-ok.json" jobs; then ok=0; fi
  if [ "$ok" -eq 1 ]; then
    printf 'PASS  self-test/取数形状校验（array/jobs/错误体）\n'
  else
    printf 'FAIL  self-test/取数形状校验（array/jobs/错误体）\n'
    st_fail=1
  fi
}

# 窗口验形（批664）：可解析且含 workflow_runs 才放行，stdout 给存在的工作流名
# （去重排序）；错误体拒收退 2。原为 ci-status.sh 内联段，抽取后首次可直测。
st_window_ok_cases() { # <夹具目录>
  local d=$1 out rc=0
  printf '{"workflow_runs":[{"name":"platforms"},{"name":"gate"},{"name":"gate"}]}' \
    >"$d/win-ok.json"
  printf '{"message":"API rate limit exceeded"}' >"$d/win-bad.json"
  out=$(rr3_window_ok "$d/win-ok.json") || rc=$?
  if [ "$rc" -eq 0 ] && [ "$out" = "gate platforms" ]; then
    printf 'PASS  self-test/窗口验形放行并给工作流名\n'
  else
    printf 'FAIL  self-test/窗口验形放行并给工作流名（rc=%s 输出 "%s"）\n' "$rc" "$out"
    st_fail=1
  fi
  rc=0
  out=$(rr3_window_ok "$d/win-bad.json" 2>/dev/null) || rc=$?
  if [ "$rc" -eq 2 ] && [ -z "$out" ]; then
    printf 'PASS  self-test/窗口错误体拒收\n'
  else
    printf 'FAIL  self-test/窗口错误体拒收（rc=%s 输出 "%s"）\n' "$rc" "$out"
    st_fail=1
  fi
}

# 外部故障态（批805）：operational 原样回、major_outage 点名、坏档静默（诊断面
# 不得把"取不到状态"渲染成仓库问题；OUTAGE 行由 rr3_outage_note 判非 operational）。
st_outage_cases() { # <夹具目录>
  local d=$1 out ok=1
  printf '{"components":[{"name":"Actions","status":"operational"}]}' >"$d/gh-ok.json"
  printf '{"components":[{"name":"Actions","status":"major_outage"}]}' >"$d/gh-bad.json"
  out=$(rr3_outage_state "$d/gh-ok.json")
  [ "$out" = "operational" ] || ok=0
  out=$(rr3_outage_state "$d/gh-bad.json")
  [ "$out" = "major_outage" ] || ok=0
  out=$(rr3_outage_state "$d/gh-none.json")
  [ -z "$out" ] || ok=0
  if [ "$ok" -eq 1 ]; then
    printf 'PASS  self-test/外部故障态（operational/outage/坏档）\n'
  else
    printf 'FAIL  self-test/外部故障态（operational/outage/坏档）\n'
    st_fail=1
  fi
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
  # 端点形状参数（批661/662）：annotations 端点的裸数组 + 声明 `array` 必须放行。
  # 形状负例由 st_json_shape_cases 直接钉（避免 4s 重试拖慢自检）；这里只证
  # "fetch_json_soft 把形状参数真的交给校验层"这条接线。
  printf '#!/bin/sh\nout=""\nwhile [ $# -gt 0 ]; do\n case "$1" in -o) out="$2"; shift 2 ;; *) shift ;; esac\ndone\n[ -n "$out" ] && printf %%s \x27[{"message":"m"}]\x27 >"$out"\nprintf 200\n' \
    >"$bin/curl"
  chmod +x "$bin/curl"
  if PATH="$bin:$PATH" fetch_json_soft https://example.invalid "$d/ann.json" array; then
    printf 'PASS  self-test/软取数按端点声明形状（array）\n'
  else
    printf 'FAIL  self-test/软取数按端点声明形状（array，实得 %s）\n' "$rr3_fetch_err"
    st_fail=1
  fi
  PATH="$old"
}

# 硬取数限流归因（批551）：403/429 必须在取数层点名"限流"并退 2，不能漏到
# "响应不可解析/合并失败"；200 一例证明不误报。假 curl 只回状态码，不触网。
st_fetch_hard_cases() { # <夹具目录>
  local d=$1 bin="$d/bin" out rc
  mkdir -p "$bin"
  printf '#!/bin/sh\nprintf 403\n' >"$bin/curl"
  chmod +x "$bin/curl"
  hdr=(-H x)
  out=$(PATH="$bin:$PATH" fetch_json https://example.invalid "$d/hard.json" 探针 2>&1); rc=$?
  if [ "$rc" -eq 2 ] && printf '%s' "$out" | grep -q 'API 限流（探针，HTTP 403'; then
    printf 'PASS  self-test/硬取数403点名限流\n'
  else
    printf 'FAIL  self-test/硬取数403点名限流（rc=%s 输出：%s）\n' "$rc" "$out"
    st_fail=1
  fi
  printf '#!/bin/sh\nprintf 200\n' >"$bin/curl"
  out=$(PATH="$bin:$PATH" fetch_json https://example.invalid "$d/hard.json" 探针 2>&1); rc=$?
  if [ "$rc" -eq 0 ]; then
    printf 'PASS  self-test/硬取数200放行\n'
  else
    printf 'FAIL  self-test/硬取数200放行（rc=%s 输出：%s）\n' "$rc" "$out"
    st_fail=1
  fi
  # 403 带响应头（批561）：限流当下就该打印重置时刻，而不是只给整点提示——
  # 最需要这个数字的时刻（已打满）恰恰走不到正常收口的 rate_note。
  cat >"$bin/curl" <<'SH'
#!/bin/sh
hdr=""
while [ $# -gt 0 ]; do
  case "$1" in
    -D) hdr="$2"; shift 2 ;;
    *) shift ;;
  esac
done
if [ -n "$hdr" ]; then
  printf 'HTTP/2 403\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: 1764741600\r\n' >"$hdr"
fi
printf 403
SH
  chmod +x "$bin/curl"
  out=$(PATH="$bin:$PATH" fetch_json https://example.invalid "$d/hard.json" 探针 "$d/hard.hdr" 2>&1); rc=$?
  if [ "$rc" -eq 2 ] && printf '%s' "$out" | grep -q '下一次重置'; then
    printf 'PASS  self-test/限流时给重置时刻\n'
  else
    printf 'FAIL  self-test/限流时给重置时刻（rc=%s 输出：%s）\n' "$rc" "$out"
    st_fail=1
  fi
}

# 缓存负结果判定（批758）：completed+success 才算"现值绿"；真红/未收口/空表/
# 错误体都算负——负结果只缓存短 TTL，恢复绿后巡检才能尽快改口。
st_runs_ok_now_cases() { # <夹具目录>
  local d=$1 ok=1 f
  printf '{"workflow_runs":[{"status":"completed","conclusion":"success"}]}' \
    >"$d/now-green.json"
  printf '{"workflow_runs":[{"status":"completed","conclusion":"failure"}]}' \
    >"$d/now-red.json"
  printf '{"workflow_runs":[{"status":"in_progress","conclusion":null}]}' \
    >"$d/now-run.json"
  printf '{"workflow_runs":[]}' >"$d/now-empty.json"
  printf '{"message":"API rate limit exceeded"}' >"$d/now-err.json"
  rr3_runs_ok_now "$d/now-green.json" || ok=0
  for f in now-red now-run now-empty now-err; do
    if rr3_runs_ok_now "$d/$f.json"; then ok=0; fi
  done
  if [ "$ok" -eq 1 ]; then
    printf 'PASS  self-test/缓存现值绿判定（success/红/在跑/空/错误体）\n'
  else
    printf 'FAIL  self-test/缓存现值绿判定（success/红/在跑/空/错误体）\n'
    st_fail=1
  fi
}

# 夹具 mtime 回拨（秒）：周程缓存 TTL 自检用，不依赖 GNU/BSD date 差异。
st_set_age() { # <文件> <秒>
  python3 - "$1" "$2" <<'PY'
import os, sys, time
p, sec = sys.argv[1], int(sys.argv[2])
t = time.time() - sec
os.utime(p, (t, t))
PY
}

# 周程缓存负结果短 TTL（批758）：红缓存超过 SCHED_NEG_TTL 即重取，绿缓存沿用
# SCHED_TTL。假 curl 只回绿体并计数，不触网。
st_sched_cache_cases() { # <夹具目录>
  local d=$1 sd="$d/sched-cache" bin="$d/bin-sched" cnt="$d/sched-calls" \
    spec="$d/spec-cache.json" old_tmpd="${tmpd:-}" old_sched="$SCHEDULED" \
    old_gate="$GATE_WORKFLOWS" old_cache="$sched_cache" old_repo="$repo" \
    cf calls
  mkdir -p "$sd" "$bin"
  tmpd="$d"
  sched_cache="$sd"
  repo="o/r"
  SCHEDULED="coverage"
  GATE_WORKFLOWS=""
  cf="$sd/o_r-coverage.json"
  printf '#!/bin/sh\nout=""\nwhile [ $# -gt 0 ]; do\n  case "$1" in -o) out="$2"; shift 2 ;; *) shift ;; esac\ndone\necho x >>"%s"\n[ -n "$out" ] && printf %%s \x27{"workflow_runs":[{"status":"completed","conclusion":"success","created_at":"2026-12-07T00:00:00Z"}]}\x27 >"$out"\nprintf 200\n' \
    "$cnt" >"$bin/curl"
  chmod +x "$bin/curl"

  # ① 红缓存、年龄 0：负缓存窗口内复用，不取数
  printf '{"workflow_runs":[{"status":"completed","conclusion":"failure"}]}' >"$cf"
  : >"$cnt"
  rm -f "$d/coverage.json"
  PATH="$bin:$PATH" build_sched_spec "$spec" >/dev/null 2>&1 || true
  calls=$(wc -l <"$cnt" | tr -d ' ')
  if [ "$calls" = 0 ]; then
    printf 'PASS  self-test/红缓存负窗口内复用\n'
  else
    printf 'FAIL  self-test/红缓存负窗口内复用（取数 %s 次）\n' "$calls"
    st_fail=1
  fi

  # ② 红缓存、年龄 10 分钟：超过负 TTL，必须重取（假 curl 回绿）
  st_set_age "$cf" 600
  : >"$cnt"
  rm -f "$d/coverage.json"
  PATH="$bin:$PATH" build_sched_spec "$spec" >/dev/null 2>&1 || true
  calls=$(wc -l <"$cnt" | tr -d ' ')
  if [ "$calls" = 1 ] && grep -q '"success"' "$cf"; then
    printf 'PASS  self-test/红缓存过期重取\n'
  else
    printf 'FAIL  self-test/红缓存过期重取（取数 %s 次）\n' "$calls"
    st_fail=1
  fi

  # ③ 绿缓存、年龄 10 分钟：未到 SCHED_TTL，复用不取数
  st_set_age "$cf" 600
  : >"$cnt"
  rm -f "$d/coverage.json"
  PATH="$bin:$PATH" build_sched_spec "$spec" >/dev/null 2>&1 || true
  calls=$(wc -l <"$cnt" | tr -d ' ')
  if [ "$calls" = 0 ]; then
    printf 'PASS  self-test/绿缓存沿用长 TTL\n'
  else
    printf 'FAIL  self-test/绿缓存沿用长 TTL（取数 %s 次）\n' "$calls"
    st_fail=1
  fi

  rm -f "$d/coverage.json"
  tmpd="$old_tmpd"
  SCHEDULED="$old_sched"
  GATE_WORKFLOWS="$old_gate"
  sched_cache="$old_cache"
  repo="$old_repo"
}

# runs 响应形状校验（批552）：限流错误体不得当缓存（一次限流会被固化 30 分钟）；
# 合法形状（含空列表）放行。纯函数，不触网。
st_runs_ok_cases() { # <夹具目录>
  local d=$1
  printf '{"workflow_runs":[]}' >"$d/runs-ok.json"
  printf '{"message":"API rate limit exceeded for 1.2.3.4."}' >"$d/runs-err.json"
  if rr3_runs_ok "$d/runs-ok.json"; then
    printf 'PASS  self-test/runs形状合法放行\n'
  else
    printf 'FAIL  self-test/runs形状合法放行\n'
    st_fail=1
  fi
  if rr3_runs_ok "$d/runs-err.json"; then
    printf 'FAIL  self-test/runs错误体拒收\n'
    st_fail=1
  else
    printf 'PASS  self-test/runs错误体拒收\n'
  fi
}

# 辅助面软取数（批571）：403 不重试（白烧请求）且原因可读；200 合法体放行；
# 200 错误体重试三次后按 json 未定。假 curl 只回状态码与夹具体，不触网。
st_runs_soft_one() { # 名称 期望rc 期望原因|- 假curl 计数文件 输出
  local rc=0
  PATH="$4:$PATH" fetch_runs_soft https://example.invalid "$6" || rc=$?
  if [ "$rc" -ne "$2" ]; then
    printf 'FAIL  self-test/%s（期望 rc=%s 实得 %s）\n' "$1" "$2" "$rc"
    st_fail=1
    return 0
  fi
  if [ "$3" != "-" ] && [ "$rr3_fetch_err" != "$3" ]; then
    printf 'FAIL  self-test/%s（期望原因 "%s" 实得 "%s"）\n' "$1" "$3" "$rr3_fetch_err"
    st_fail=1
    return 0
  fi
  printf 'PASS  self-test/%s\n' "$1"
}

st_runs_soft_cases() { # <夹具目录>
  local d=$1 bin="$d/bin-runs" old="$PATH" cnt="$d/runs-calls"
  mkdir -p "$bin"
  hdr=(-H x)
  # 假 curl：解析 -o 把夹具体落盘，打印状态码；每次调用记一笔。
  st_soft_curl() { # <状态码> <体>
    printf '#!/bin/sh\nout=""\nwhile [ $# -gt 0 ]; do\n case "$1" in -o) out="$2"; shift 2 ;; *) shift ;; esac\ndone\necho x >>"%s"\n[ -n "$out" ] && printf %%s \x27%s\x27 >"$out"\nprintf %s\n' \
      "$cnt" "$2" "$1" >"$bin/curl"
    chmod +x "$bin/curl"
  }
  : >"$cnt"
  st_soft_curl 403 '{"message":"API rate limit exceeded"}'
  st_runs_soft_one 限流不重试且原因可读 1 "HTTP 403（限流）" "$bin" "$cnt" "$d/soft-403.json"
  if [ "$(wc -l <"$cnt" | tr -d ' ')" = 1 ]; then
    printf 'PASS  self-test/限流只请求一次\n'
  else
    printf 'FAIL  self-test/限流只请求一次（实得 %s 次）\n' "$(wc -l <"$cnt")"
    st_fail=1
  fi
  : >"$cnt"
  st_soft_curl 200 '{"workflow_runs":[]}'
  st_runs_soft_one 合法体放行 0 - "$bin" "$cnt" "$d/soft-ok.json"
  : >"$cnt"
  st_soft_curl 200 '{"oops":1}'
  st_runs_soft_one 错误体重试后按未定 1 json "$bin" "$cnt" "$d/soft-bad.json"
  printf '#!/bin/sh\nexit 28\n' >"$bin/curl"
  chmod +x "$bin/curl"
  st_runs_soft_one 断网原因可读 1 "curl rc=28" "$bin" "$cnt" "$d/soft-net.json"
  PATH="$old"
}
