#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 巡检自检的"取数域"（批564 从 ci_selftest.sh 按职责拆出，守 500 行硬线）：
# 限额余量与重置时刻、软取数失败原因、硬取数限流归因、runs 响应形状四族。
# source 引入，不单独执行。
#
# 依赖：rate_note / rr3_reset_at / fetch_json / fetch_json_soft 与被判函数
# rr3_runs_ok（均在 lib/ci_fetch.sh），以及自检入口的 st_fail 累加标志。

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
