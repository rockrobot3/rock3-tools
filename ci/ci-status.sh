#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# rock3 CI 漂红巡检：只读 GitHub REST，回答"当前 dev 头在各条流水线上是什么结论"
# ——把每拍手工 curl 的动作固化成一条命令。取数两级（批401）：先取该分支最近 20 条
# run（1 次请求），门禁流水线不在窗口里再按 workflow 补一条，等价于"逐 workflow 取
# 最新"，常见只花 1–2 次匿名请求。
#
# 为什么不按分支取"最近 N 条再分组"（2026-11-30 批399 根因）：每拍推送会产生
# gate/integration/platforms 三条 run，连续几次推送就把小时级的 buildroot run 挤出
# 窗口；实测 buildroot 的 image job 仍 in_progress 时，它已不在最近 10 条里，巡检
# 报"全 OK"——对最长、最重的那条流水线失明，正是本工具最该防的假绿。门禁流水线
# （GATE_WORKFLOWS）缺窗口时按 workflow 补取，与推送次数无关。
#
# 判据（退出码；机制单点在 lib/ci_verdict.py 与 lib/ci_sched.py，与 tools/ci/README.md 同文）：
#   0 = 各 workflow 最新一条均 success（cancelled 不落在本地头不算红：由下一拍
#       覆盖），且各周程 workflow 的锚龄在宽限内
#   1 = 任一最新一条 failure / timed_out / action_required / stale，且作业级取数
#       证实其中有真失败作业
#   2 = 任一最新一条仍在跑、本地头没有任何 run、本地头最新一条被取消（取消不是
#       结论，必须由后续推送补覆盖）、红 run 的作业全是 cancelled（runner 未获取/
#       上游连带，覆盖未发生，批471），或周程失活/周程取数失败（批421/424）
#
# 为什么"上一头仍在跑"也报 2：纯文档提交被 paths-ignore 跳过时本地头没有 run，
# 而上一头的平台腿可能还没跑完——只看本地头会把"未定"读成绿（2026-11-27 批172
# 实测病形：头绿 + 上一头 platforms in_progress，旧实现退出 0）。
#
# 只读面：匿名可读 runs 列表（公开仓库）；job 日志需鉴权（403 已实证），本脚本不碰。
# env GITHUB_TOKEN 可选，仅用于提高 API 限额（未设置即匿名）。
#
# 用法: bash tools/ci/ci-status.sh [--branch dev/hubs-01] [--repo owner/name] [--self-test]
set -u

verdict_py="$(cd "$(dirname "$0")" && pwd)/lib/ci_verdict.py"
sched_py="$(cd "$(dirname "$0")" && pwd)/lib/ci_sched.py"
repo_root=$(cd "$(dirname "$0")/../.." && pwd)
# 周程宽限：两倍周期间隔（周一 cron + 实测 5–6h 调度延迟）；入册日也按此宽限，
# 防"刚入册还没到第一个周期"误报（批421）。
STALE_DAYS=14
# 周程取数缓存 TTL（批423）：周程以"天"为尺度，每拍重新取数是白烧匿名限额；
# 半小时内的结果复用（缓存键含 repo，换仓不串）。
SCHED_TTL=1800
sched_cache="${TMPDIR:-/tmp}/rr3-ci-sched"
mkdir -p "$sched_cache" 2>/dev/null || true
# 带 schedule 的 workflow（以仓内文件为真值，不维护第二份名单）。
SCHEDULED=""
for f in "$repo_root"/.github/workflows/*.yml; do
  if grep -q '^  schedule:' "$f"; then
    SCHEDULED="$SCHEDULED $(basename "$f" .yml)"
  fi
done
# 巡检面清单：仓内全部流水线文件。新增 workflow 须同批加进这里，否则巡检对它失明
# （判据"按名分组"只覆盖列出来的 workflow——漏列即静默放过；self_test 有集合比对照守）。
WORKFLOWS="buildroot.yml coverage.yml gate.yml integration.yml platforms.yml publish.yml release-anon.yml"
# 每拍必跑的门禁流水线（显示名 = workflow 名）：窗口里缺席时必须补取，其余流水线
# （周程/发布面）只在窗口里出现时参与判读，缺席按"本分支无新 run"处理。
GATE_WORKFLOWS="gate integration platforms buildroot"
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

# 作业响应的红/取消点名渲染（批466）：纯函数面，自检直接调用（不触网）。
# 字段分隔用 \x1f（非空白 IFS）——cancelled 作业的步骤列为空，制表符属 IFS 空白
# 会被 read 折叠成单个分隔符，空列吞掉第三列（实测把"被取消"渲染成"失败步骤 cancelled"）。
red_jobs_render() { # <workflow> <head7> <jobs.json>
  local rname=$1 rhead=$2 jf=$3 out
  out="$(python3 "$verdict_py" --red-jobs "$jf" 2>&1)" || {
    printf 'RED-JOB  %s（head %s）：作业响应不可解析（%s）\n' "$rname" "$rhead" "$out"
    return 0
  }
  if [ -z "$out" ]; then
    printf 'RED-JOB  %s（head %s）：作业级未命中（可能刚转红，作业列表尚未更新）\n' \
      "$rname" "$rhead"
    return 0
  fi
  while IFS=$'\x1f' read -r jname steps concl; do
    if [ "$concl" = "cancelled" ]; then
      # 取消不是结论，也不许武断归因（批467）：容量未获取与上游失败连带都是
      # cancelled，作业自身没有失败步骤；具体哪一种看 check-run 注解，别猜。
      printf 'RED-JOB  %s（head %s）：job %s 被取消（取消不是结论：runner 未获取或上游失败连带，均非本作业失败；须下一拍补覆盖）\n' \
        "$rname" "$rhead" "$jname"
    elif [ -n "$steps" ]; then
      printf 'RED-JOB  %s（head %s）：job %s 红，失败步骤 %s\n' \
        "$rname" "$rhead" "$jname" "$steps"
    else
      printf 'RED-JOB  %s（head %s）：job %s 红（无失败步骤明细）\n' \
        "$rname" "$rhead" "$jname"
    fi
  done <<<"$out"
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
  st_jobs_cases "$d"
  st_chips_cases "$d"
  # 周程活性判据自检（批421）：只喂夹具、不触网。
  python3 "$sched_py" --self-test || st_fail=1
  [ "$st_fail" -eq 0 ] || return 3
  return 0
}

# 巡检清单与仓内 workflow 文件的集合比对（self_test 的一例，不触网）。
st_list_check() {
  local root on_disk listed
  root=$(cd "$(dirname "$0")/../.." && pwd)
  on_disk=$(cd "$root" && for f in .github/workflows/*.yml; do basename "$f"; done | sort)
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

branch="dev/hubs-01"
repo="rockrobot3/rockrobot3"
# 五芯片具名腿校验默认开（批479）：默认关的门等于不存在——本仓已有"加了检查但
# 从不生效"的病形；--no-chips 只用于省匿名请求（60 次/小时）的应急场景。
chips=1
while [ $# -gt 0 ]; do
  case "$1" in
    --branch) branch="${2:?--branch 缺参数}"; shift 2 ;;
    --repo) repo="${2:?--repo 缺参数}"; shift 2 ;;
    --no-chips) chips=0; shift ;;
    --self-test) self_test; exit $? ;;
    *)
      echo "用法: $0 [--branch <名>] [--repo <owner/name>] [--no-chips] [--self-test]" >&2
      exit 2
      ;;
  esac
done

qlocal=$(git rev-parse HEAD 2>/dev/null || true)
enc=$(python3 -c 'import sys,urllib.parse;print(urllib.parse.quote(sys.argv[1],safe=""))' "$branch")
hdr=(-H "Accept: application/vnd.github+json")
if [ -n "${GITHUB_TOKEN:-}" ]; then
  hdr+=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
fi

# 两级取数（批401）：先取一次该分支最近 20 条 run（1 次请求）；门禁流水线
# （GATE_WORKFLOWS）若不在窗口里，再按 workflow 各补一条 per_page=1。窗口内出现
# 的 workflow 的最新一条必在窗口内（runs 按 created_at 全局倒序），所以"窗口 +
# 缺门禁补取"等价于"逐 workflow 取最新"，而常见情况只花 1–2 次请求——匿名限额
# 60 次/小时，逐 workflow 全取会在每次巡检 7 次请求下把频繁巡检打满。
fetch_json() { # <url> <out> <标签>
  local ok=0
  for _ in 1 2 3; do
    if curl -s -m 25 "${hdr[@]}" -o "$2" "$1"; then
      ok=1
      break
    fi
    sleep 2
  done
  if [ "$ok" != 1 ]; then
    echo "ci-status: API 请求失败（$3，网络或限流，已重试 3 次）" >&2
    exit 2
  fi
}

tmpd=$(mktemp -d "${TMPDIR:-/tmp}/rr3-ci-runs.XXXXXX")
trap 'rm -rf "$tmpd"' EXIT INT TERM
window="$tmpd/window.json"
fetch_json "https://api.github.com/repos/${repo}/actions/runs?branch=${enc}&per_page=20" \
  "$window" window
files=("$window")
# 窗口响应必须先验形（鉴权/限流/半包都会给出可解析但缺 workflow_runs 的 JSON）：
# 解析失败按"未定"退出，不把空集当成"各流水线都绿"。
if ! present=$(python3 - "$window" <<'PY'
import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        runs = json.load(f)["workflow_runs"]
except Exception as e:
    print(f"ci-status: 窗口响应不可解析（{e}）", file=sys.stderr)
    sys.exit(2)
print(" ".join(sorted({r.get("name") or "" for r in runs})))
PY
); then
  exit 2
fi
for name in $GATE_WORKFLOWS; do
  case " $present " in
  *" $name "*) continue ;;
  esac
  f="$tmpd/${name}.json"
  fetch_json \
    "https://api.github.com/repos/${repo}/actions/workflows/${name}.yml/runs?branch=${enc}&per_page=1" \
    "$f" "$name"
  files+=("$f")
done

if ! python3 "$verdict_py" --merge "${files[@]}" >"$tmpd/merged.json"; then
  echo "ci-status: 响应合并失败（见上）" >&2
  exit 2
fi

# 周程活性取数（批421）：已在窗口/已按门禁补取的复用，其余按 workflow 补一条
# （schedule 一律在默认分支上跑，不带 branch 过滤）。
build_sched_spec() { # <out>
  local out=$1 name f added first=1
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
      if [ -f "$cf" ] && [ "$(python3 -c 'import os,sys,time
print(int(time.time()-os.path.getmtime(sys.argv[1])))' "$cf")" -lt "$SCHED_TTL" ]; then
        cp "$cf" "$f"
      else
        fetch_json \
          "https://api.github.com/repos/${repo}/actions/workflows/${name}.yml/runs?per_page=1" \
          "$f" "${name}周程"
        # 缓存落盘靠 rename 原子替换（批425）：直接 cp 到目标时，写入中断会留下
        # 半截 JSON，下一拍读缓存即"响应不可解析"——缓存设施不该制造新的未定。
        if cp "$f" "$cf.tmp" 2>/dev/null; then
          mv "$cf.tmp" "$cf" 2>/dev/null || true
        fi
      fi
    fi
    added=$(git -C "$repo_root" log --diff-filter=A --format=%cI -1 -- \
      ".github/workflows/${name}.yml" | tail -1)
    [ "$first" -eq 1 ] || printf ',' >>"$out"
    printf '{"name":"%s","runs":"%s","added":"%s"}' "$name" "$f" "$added" >>"$out"
    first=0
  done
  printf ']}' >>"$out"
}

# 软取数（批440）：红已有结论，作业级点名是增益信息——取数失败只返回非零，
# 由调用方按"未定"附注，不改变巡检退出码。
fetch_json_soft() { # <url> <out>
  local i
  for i in 1 2 3; do
    if curl -s -m 25 "${hdr[@]}" -o "$2" "$1" \
      && python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert isinstance(d.get("jobs"), list)' "$2" 2>/dev/null; then
      return 0
    fi
    sleep 2
  done
  return 1
}

# 红时作业级点名（批440）：workflow 结论只说"这条腿红了"，作业/步骤名才能直接
# 定位。作业列表匿名可读（job 日志需鉴权，本脚本不碰），只在 rc=1 时取数；
# 渲染住 red_jobs_render（自检可直接喂夹具，不必触网）。
red_jobs_note() { # <merged.json>
  local merged=$1 rid rname rhead jf
  while IFS=$'\t' read -r rid rname rhead; do
    [ -n "$rid" ] || {
      printf 'RED-JOB  %s（head %s）：响应缺 run id，跳过作业级点名\n' "$rname" "$rhead"
      continue
    }
    jf="$tmpd/jobs-$rid.json"
    if ! fetch_json_soft \
      "https://api.github.com/repos/${repo}/actions/runs/${rid}/jobs?per_page=50" "$jf"; then
      printf 'RED-JOB  %s（head %s）：作业级取数失败（限额/网络，未定）\n' "$rname" "$rhead"
      continue
    fi
    red_jobs_render "$rname" "$rhead" "$jf"
    # 分类（批471）：区分"有真失败作业"与"只有取消"——后者覆盖未发生，不能算红。
    python3 "$verdict_py" --classify "$jf" >/dev/null 2>&1
    case $? in
      0) rj_fail=1 ;;
      2) rj_undet=1 ;;
      *) rj_fail=1 ;;
    esac
  done < <(python3 "$verdict_py" --red-runs "$merged" 2>/dev/null)
}

# 五芯片具名腿实测校验（批479）：run 绿只证明"跑过的都绿"，不证明"该跑的腿都
# 跑了"——腿被 `if:` 或改名静默跳过时 platforms 仍可 success。按显示名前缀配对
# （判据住 ci_verdict.chip_legs），缺一条即未定。取数失败同样未定，绝不读成绿。
chip_note() { # <merged.json>；缺腿/取不到数返回 2
  local merged=$1 rid out crc=0
  rid=$(python3 "$verdict_py" --latest-id platforms "$merged" 2>/dev/null)
  if [ -z "$rid" ] || ! fetch_json_soft \
    "https://api.github.com/repos/${repo}/actions/runs/${rid}/jobs?per_page=50" \
    "$tmpd/chip-jobs.json"; then
    printf 'CHIPS  未见 platforms run 或作业取数失败（未定）\n'
    return 2
  fi
  out=$(python3 "$verdict_py" --chip-legs "$tmpd/chip-jobs.json" 2>&1) || crc=$?
  printf 'CHIPS  %s\n' "$(printf '%s\n' "$out" | head -1)"
  if [ "$crc" -ne 0 ]; then
    printf '%s\n' "$out" | sed -n '2,6p'
    printf 'ci-status: 五芯片覆盖缺失（该跑的腿没跑）——按未定计\n'
    return 2
  fi
  return 0
}

rc=0
python3 "$verdict_py" "$tmpd/merged.json" "$qlocal" || rc=$?
if [ "$rc" -eq 1 ]; then
  rj_fail=0
  rj_undet=0
  red_jobs_note "$tmpd/merged.json"
  # 红仅由取消作业构成 = 覆盖未发生：按未定计（rc=2），但仍不是绿（批471）。
  if [ "$rj_fail" -eq 0 ] && [ "$rj_undet" -eq 1 ]; then
    printf 'ci-status: 红仅来自取消作业（覆盖未发生）——按未定计，须下一拍补覆盖\n'
    rc=2
  fi
fi
if [ "$chips" -eq 1 ]; then
  chip_rc=0
  chip_note "$tmpd/merged.json" || chip_rc=$?
  if [ "$chip_rc" -ne 0 ] && [ "$rc" -eq 0 ]; then
    rc=2
  fi
fi
sched_spec="$tmpd/sched.json"
sched_rc=0
if build_sched_spec "$sched_spec"; then
  python3 "$sched_py" "$sched_spec" || sched_rc=$?
else
  sched_rc=2
fi
if [ "$sched_rc" -ne 0 ] && [ "$rc" -eq 0 ]; then
  rc=2
fi
exit "$rc"
