#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ci-status 取数面（批482 从巡检主脚本下沉）：只做 GitHub REST 取数与周程取数缓存，
# 判据不在这里（住 lib/ci_verdict.py 与 lib/ci_sched.py）。source 引入，不单独执行。
#
# 依赖主脚本在 source 后、调用前设好的全局（函数体在调用时解析，定义时不求值）：
#   hdr         请求头数组（Accept + 可选 Authorization）
#   repo        owner/name
#   tmpd        本拍临时目录（响应落盘处）
#   sched_cache 周程取数缓存目录
#   SCHEDULED   带 schedule 的 workflow 名清单（仓内文件为真值）
#   SCHED_TTL   缓存 TTL（秒）
#   STALE_DAYS  周程宽限（天）
#   repo_root   仓根（`git log -1 -- 路径` 取入册日）

# 两级取数（批401）：先取一次该分支最近 20 条 run（1 次请求）；门禁流水线
# （GATE_WORKFLOWS）若不在窗口里，再按 workflow 各补一条 per_page=1。窗口内出现
# 的 workflow 的最新一条必在窗口内（runs 按 created_at 全局倒序），所以"窗口 +
# 缺门禁补取"等价于"逐 workflow 取最新"，而常见情况只花 1–2 次请求——匿名限额
# 60 次/小时，逐 workflow 全取会在每次巡检 7 次请求下把频繁巡检打满。
# 限额重置时刻单点（批562）：读响应头的 x-ratelimit-reset，按本机时区给 HH:MM；
# 头缺失/不可解析返回 1（调用方退回兜底文案）。两处消费（403 分支与 rate_note）
# 共用这一份解析，macOS 走 -r、GNU 走 -d。
rr3_reset_at() { # <响应头文件>
  local reset
  [ -n "${1:-}" ] && [ -f "${1:-}" ] || return 1
  reset=$(grep -i '^x-ratelimit-reset:' "$1" 2>/dev/null | tail -1 | tr -dc '0-9')
  [ -n "$reset" ] || return 1
  date -r "$reset" +%H:%M 2>/dev/null || date -d "@$reset" +%H:%M 2>/dev/null
}

fetch_json() { # <url> <out> <标签> [响应头文件]
  local ok=0 err=0 code="" at cmd=(curl -s -m 25)
  # 响应头落盘用参数数组拼（不写 "${arr[@]}" 空展开：macOS bash 3.2 在 set -u 下
  # 对空数组展开会报 unbound，CI 是 bash 5、本地是 3.2，必须两边都活）。
  [ -n "${4:-}" ] && cmd+=(-D "$4")
  # HTTP 状态走 stdout（body 仍落 -o 文件）：403/429 是限流，必须单独点名——否则
  # 错误体被当成 runs 响应，报成"响应不可解析/合并失败"，卡住时查错方向（批551）。
  cmd+=("${hdr[@]}" -w '%{http_code}' -o "$2" "$1")
  for _ in 1 2 3; do
    code=$("${cmd[@]}") && { ok=1; break; }
    err=$?
    sleep 2
  done
  if [ "$ok" != 1 ]; then
    # curl rc 一起回显（批543）：23 写盘不可写、28 超时、6 DNS、7 连接——"网络或
    # 限流"一句话会把落盘问题也盖进去，卡住时看不出该查哪一面。
    echo "ci-status: API 请求失败（${3}，curl rc=${err}；网络/限流/落盘，已重试 3 次）" >&2
    exit 2
  fi
  case "$code" in
  403 | 429)
    # 限流当下就给出重置时刻（批561）：403 响应同样带 x-ratelimit-reset，而
    # `rate_note` 只在正常收口时读它——最需要这个数字的时刻反而看不到。
    # 解析单点在 rr3_reset_at（批562）。
    at=$(rr3_reset_at "${4:-}" 2>/dev/null || true)
    if [ -n "$at" ]; then
      echo "ci-status: API 限流（${3}，HTTP ${code}；下一次重置 ${at}，见响应头）" >&2
    else
      echo "ci-status: API 限流（${3}，HTTP ${code}；匿名限额 60/h，等下个整点重置）" >&2
    fi
    exit 2
    ;;
  esac
}

# 全局 runs 复核取数（批608）：`runs?branch=` 索引实测滞后 30min+，刚推送的头
# 会被误报"尚无 run"；无 branch 的全局列表一次请求即可见新 run，按 head_branch
# 客户端过滤后与窗口响应合并。失败按 fetch_json 的纪律（限流/网络即退 2）。
fetch_global_runs() { # <out> <branch>
  local raw="$1.raw"
  fetch_json \
    "https://api.github.com/repos/${repo}/actions/runs?per_page=100" \
    "$raw" "全局复核"
  python3 "$verdict_py" --filter-branch "$raw" "$2" >"$1" || return 1
}

# 限额余量（批484）：匿名 60 次/小时，打满时巡检只能报"未定"，但说不清是网络还是
# 限额。余量就在同一次响应的 x-ratelimit-remaining 头里——落盘解析，零额外请求。
# 接近限额时再读 x-ratelimit-reset（批560）：重置时刻是响应头真值，比"下个整点"
# 精确（GitHub 按滚动窗口/账号时刻算，不保证整点）；macOS 走 -r、GNU 走 -d。
rate_note() { # <响应头文件>
  local n at
  n=$(grep -i '^x-ratelimit-remaining:' "$1" 2>/dev/null | tail -1 | tr -dc '0-9')
  if [ -z "$n" ]; then
    printf 'RATE  限额余量未知（响应头缺失，按未定看取数面）\n'
    return 0
  fi
  printf 'RATE  剩余 %s/60（匿名）\n' "$n"
  if [ "$n" -lt 10 ]; then
    at=$(rr3_reset_at "$1" 2>/dev/null || true)
    if [ -n "$at" ]; then
      printf 'RATE  接近限额：下一次重置 %s（响应头真值）\n' "$at"
    else
      printf 'RATE  接近限额：后续取数失败先按限流解释，等下个整点重置\n'
    fi
  fi
  return 0
}

# runs 响应形状校验（批552）：缓存与取数结果必须含 `workflow_runs` 列表。限流时
# GitHub 仍可能回 200/403 的错误体（`{"message":"API rate limit exceeded"}`），
# 旧实现在此写缓存——一次限流被固化 30 分钟，后续每拍都判"周程取数失败"，即使
# 配额早已恢复。形状不对即不写缓存，坏缓存当场删掉。
rr3_runs_ok() { # <json>；0 = 含 workflow_runs 列表
  python3 -c 'import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    d = json.load(f)
sys.exit(0 if isinstance(d.get("workflow_runs"), list) else 1)' "$1" 2>/dev/null
}

# 缓存里的最新 run 是否 success（批758）：负结果（真红/未收口/无 run）只留短 TTL——
# 周程恢复绿后巡检不该继续拿 30 分钟前的红当现值（2026-12-07 实测：coverage 修复
# 后新拍已 success，巡检仍报红直至缓存过期）。形状坏按负结果处理（保守重取）。
rr3_runs_ok_now() { # <json>；0 = 最新一条 completed + success
  python3 -c 'import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    d = json.load(f)
runs = d.get("workflow_runs") or []
r = runs[0] if runs else {}
sys.exit(0 if r.get("status") == "completed" and r.get("conclusion") == "success" else 1)' \
    "$1" 2>/dev/null
}

# 周程活性取数（批421）：已在窗口/已按门禁补取的复用，其余按 workflow 补一条
# （schedule 一律在默认分支上跑，不带 branch 过滤）。「verdict」位（批570）标出
# 是否判结论：每拍门禁腿（GATE_WORKFLOWS）的最新 run 已由漂红判据逐拍判定，周程面
# 只判活性——否则推送触发的在跑 run 会被渲染成"周程未收口"（真跑抓到过）；只有
# 巡检不逐拍覆盖的周程（coverage/release-anon 等）才需要在这里补结论判定。
build_sched_spec() { # <out>
  local out=$1 name f added first=1 judge_conc age ttl
  : >"$out"
  if [ -z "${SCHEDULED// /}" ]; then
    echo "ci-status: 周程清单打空（schedule 探测失效，fail-closed）" >&2
    return 1
  fi
  printf '{"days":%s,"now":"%s","items":[' "$STALE_DAYS" \
    "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >"$out"
  for name in $SCHEDULED; do
    f="$tmpd/${name}.json"
    cf="$sched_cache/${repo//\//_}-${name}.json"
    if [ ! -f "$f" ]; then
      age=-1
      ttl=$SCHED_TTL
      if [ -f "$cf" ]; then
        age=$(python3 -c 'import os,sys,time
print(int(time.time()-os.path.getmtime(sys.argv[1])))' "$cf")
        # 负缓存短 TTL（批758）：缓存里最新 run 不是 success 时只信 SCHED_NEG_TTL
        # 秒——周程恢复绿后不必再等满 30 分钟；绿结果仍按 SCHED_TTL 省匿名配额。
        if [ "$age" -lt "$SCHED_TTL" ] && ! rr3_runs_ok_now "$cf"; then
          ttl=$SCHED_NEG_TTL
        fi
      fi
      if [ -f "$cf" ] && [ "$age" -ge 0 ] && [ "$age" -lt "$ttl" ] && rr3_runs_ok "$cf"; then
        cp "$cf" "$f"
      else
        fetch_json \
          "https://api.github.com/repos/${repo}/actions/workflows/${name}.yml/runs?per_page=1" \
          "$f" "${name}周程"
        # 缓存落盘靠 rename 原子替换（批425）：直接 cp 到目标时，写入中断会留下
        # 半截 JSON，下一拍读缓存即"响应不可解析"——缓存设施不该制造新的未定。
        # 写前先验形（批552）：错误体不进缓存，坏缓存同时清掉。
        if rr3_runs_ok "$f" && cp "$f" "$cf.tmp" 2>/dev/null; then
          mv "$cf.tmp" "$cf" 2>/dev/null || true
        else
          rm -f "$cf"
        fi
      fi
    fi
    added=$(git -C "$repo_root" log --diff-filter=A --format=%cI -1 -- \
      ".github/workflows/${name}.yml" | tail -1)
    judge_conc=1
    case " $GATE_WORKFLOWS " in *" $name "*) judge_conc=0 ;; esac
    [ "$first" -eq 1 ] || printf ',' >>"$out"
    printf '{"name":"%s","runs":"%s","added":"%s","verdict":%d}' \
      "$name" "$f" "$added" "$judge_conc" >>"$out"
    first=0
  done
  printf ']}' >>"$out"
}

# JSON 形状校验（单点，批661）：软取数按端点声明期望——jobs 端点要含 jobs 数组，
# annotations 端点是裸数组。旧实现只认 jobs 形状，把合法的注解数组误报成 "json"：
# 红作业注解因此从未在真实 API 上取到（自检把取数层 mock 掉，掩盖了这条缝）。
rr3_json_shape() { # <file> <jobs|array|caches>
  python3 - "$1" "$2" <<'PY'
import json, sys
try:
    d = json.load(open(sys.argv[1], encoding="utf-8"))
except Exception:
    sys.exit(1)
FIELDS = {"jobs": "jobs", "caches": "actions_caches"}
if sys.argv[2] == "array":
    ok = isinstance(d, list)
else:
    ok = isinstance(d.get(FIELDS.get(sys.argv[2], "jobs")), list)
sys.exit(0 if ok else 1)
PY
}

# 软取数（批440）：红已有结论，作业级点名是增益信息——取数失败只返回非零，
# 由调用方按"未定"附注，不改变巡检退出码。失败原因写 `rr3_fetch_err`（批544）：
# `curl rc=N`、`HTTP 403/429（限流）` 或 `json`——限流单列且不重试（批572：旧实现
# 把 403 当成"响应形状坏"，重试三次后报 json，卡住时查错方向）。
fetch_json_soft() { # <url> <out> [jobs|array]
  local i http rc shape="${3:-jobs}"
  rr3_fetch_err=""
  for i in 1 2 3; do
    http=$(curl -s -m 25 "${hdr[@]}" -w '%{http_code}' -o "$2" "$1")
    rc=$?
    if [ "$rc" -ne 0 ]; then
      rr3_fetch_err="curl rc=$rc"
      sleep 2
      continue
    fi
    case "$http" in
    403 | 429)
      rr3_fetch_err="HTTP ${http}（限流）"
      return 1
      ;;
    esac
    if rr3_json_shape "$2" "$shape"; then
      return 0
    fi
    rr3_fetch_err="json"
    sleep 2
  done
  return 1
}

# 软取数（runs 形状，批571）：辅助判据（发布面）专用——取不到数只该让辅助面自己
# 未定，不能吞掉已算出的漂红结论与远端面（真跑：限额在 publish 请求处打满，整条
# 巡检在 REMOTE 之前中止）。限流不重试（403/429 重试只是白烧请求），其余失败
# 重试两次；原因写 rr3_fetch_err，调用方渲染成 NOTE 行。
fetch_runs_soft() { # <url> <out>
  local i http rc
  rr3_fetch_err=""
  for i in 1 2 3; do
    http=$(curl -s -m 25 "${hdr[@]}" -w '%{http_code}' -o "$2" "$1")
    rc=$?
    if [ "$rc" -ne 0 ]; then
      rr3_fetch_err="curl rc=$rc"
      sleep 2
      continue
    fi
    case "$http" in
    403 | 429)
      rr3_fetch_err="HTTP ${http}（限流）"
      return 1
      ;;
    esac
    rr3_runs_ok "$2" && return 0
    rr3_fetch_err="json"
    sleep 2
  done
  return 1
}

# 外部故障态解析（批805）：githubstatus 组件表 → "Actions" 组件状态（找不到/坏档
# 回空）。纯函数，自检直测；巡检只在非 operational 时渲染 OUTAGE 行。
rr3_outage_state() { # <components.json>
  python3 - "$1" <<'PY'
import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        d = json.load(f)
except Exception:
    sys.exit(0)
for c in d.get("components", []):
    if c.get("name") == "Actions":
        print(c.get("status", ""))
        break
PY
}

# OUTAGE 行（批805）：Actions 故障期推送不产生 run，"缺 run"不是仓库覆盖缺口。
# 只诊断不改退出码；取不到状态（网络/坏档）静默——诊断面不阻断主判据。
rr3_outage_note() { # <落盘路径>
  local st
  curl -s -m 5 https://www.githubstatus.com/api/v2/components.json -o "$1" || return 0
  st=$(rr3_outage_state "$1")
  case "$st" in
  "" | operational) return 0 ;;
  esac
  printf 'OUTAGE  GitHub Actions: %s（外部故障；缺 run 按未定计，不是覆盖缺口）\n' "$st"
}
