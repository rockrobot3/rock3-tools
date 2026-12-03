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
#       覆盖），且各周程 workflow 的锚龄在宽限内、最新 run 结论 success，发布面
#       publish 最近一条结论 success（批571）
#   1 = 任一最新一条 failure / timed_out / action_required / stale，且作业级取数
#       证实其中有真失败作业（脚本自身崩溃不算：统一收尾把异常 1 映射为 2，批542）；
#       或周程最新 run 真红（批570——周程锚此前只判活性，失败 run 被挤出窗口后无人再看）；
#       或发布面 publish 最近一条真红（批571——标签构建不在分支窗口，失败无判据消费）
#   2 = 任一最新一条仍在跑、本地头没有任何 run、某条每拍腿缺本地头的 run（COVER，
#       批536：自该腿最新头以来的改动含非文档文件，paths-ignore 不应跳过；buildroot
#       按 paths 白名单判，改动触达其触发面才要求覆盖，批548）、本地头
#       最新一条被取消（取消不是结论，必须由后续推送补覆盖）、红 run 的作业全是
#       cancelled（runner 未获取/上游连带，覆盖未发生，批471），或周程失活/最新 run
#       未收口/取数失败（批570）、发布面未收口/取消/无 run/取数失败（批571）
#
# 为什么"上一头仍在跑"也报 2：纯文档提交被 paths-ignore 跳过时本地头没有 run，
# 而上一头的平台腿可能还没跑完——只看本地头会把"未定"读成绿（2026-11-27 批172
# 实测病形：头绿 + 上一头 platforms in_progress，旧实现退出 0）。
#
# 卡点信息（批572）：未收口行带"已运行 Nm"（created_at 零成本）；非 platforms 腿
# 超过 STUCK_MIN 时单取一次作业列表，打印 `STUCK <腿>：job X 步骤 "Y" 已运行 Nm`
# ——平台面已由 SLOW 行覆盖。该行只诊断，不改退出码。
#
# 只读面：匿名可读 runs 列表（公开仓库）；job 日志需鉴权（403 已实证），本脚本不碰。
# env GITHUB_TOKEN 可选，仅用于提高 API 限额（未设置即匿名）。
#
# 用法: bash tools/ci/ci-status.sh [--branch dev/hubs-01] [--repo owner/name]
#       [--head <sha>] [--no-chips] [--self-test]
#
# --head 是失败取证模式（批661）：审计**任一已推送的历史头**（须在本地对象库），
# 只回答"该头的各流水线结论 + 红作业/注解"，不看当前分支指针是否推进——用于
# 复现红拍、与手工 check-runs 四步对拍。默认（不带 --head）仍判当前 HEAD。
set -u

ci_dir="$(cd "$(dirname "$0")" && pwd)"
verdict_py="$ci_dir/lib/ci_verdict.py"
sched_py="$ci_dir/lib/ci_sched.py"
release_py="$ci_dir/lib/ci_release.py"
busy_py="$ci_dir/lib/ci_busy.py"
repo_root=$(cd "$ci_dir/../.." && pwd)
# 周程宽限：两倍周期间隔（周一 cron + 实测 5–6h 调度延迟）；入册日也按此宽限，
# 防"刚入册还没到第一个周期"误报（批421）。
STALE_DAYS=14
# 周程取数缓存 TTL（批423）：周程以"天"为尺度，每拍重新取数是白烧匿名限额；
# 半小时内的结果复用（缓存键含 repo，换仓不串）。
SCHED_TTL=1800
# 本地头补取记忆 TTL（批529）：同一头复核一轮仍零命中（文档头被 paths-ignore
# 跳过是常态）时，5 分钟内不再重复花那 5 次匿名请求；新 run 出现后最多晚一个
# TTL 被看见——窗口本身仍是主取数面，这条只省"明知没有还反复问"的部分。
RETRY_TTL=300
# 卡点阈值（批572）：非 platforms 的每拍腿超过这个时长才单取一次作业列表点名
# 在跑作业与步骤。低于阈值的等待是常态（gate 全量 check 约 5–8 分钟），逐拍取数
# 会把匿名限额打满；platforms 不受此限（SLOW 行用已有的 jobs 响应）。
STUCK_MIN=20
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
WORKFLOWS="buildroot.yml coverage.yml gate.yml hosts.yml integration.yml platforms.yml publish.yml release-anon.yml"
# 每拍必跑的门禁流水线（显示名 = workflow 名）：窗口里缺席时必须补取，其余流水线
# （周程/发布面）只在窗口里出现时参与判读，缺席按"本分支无新 run"处理。
# hosts（批518 从 platforms 分出）同样是每拍腿：纯文档头被 paths-ignore 跳过时，
# 不补取就会把"宿主面未跑"读成绿。
GATE_WORKFLOWS="gate integration platforms buildroot hosts"
# 逐头覆盖面的判据集（批536）：这四条在每次非文档推送上都该留下 run——gate 无
# paths-ignore；其余三条的 paths-ignore 只跳过 docs/** 与 **.md。buildroot 走
# paths 白名单（只在其触发路径变更时跑），不在"每拍腿"里，不能按同一规则要求。
PER_PUSH_WORKFLOWS="gate hosts integration platforms"
# 恢复面清单（批519）：从工作流文件派生，不维护第二份名单——批518 把 hosts 单列成
# 册时，末行文案还硬写着"gate/integration/platforms"，新增的门禁腿就不在恢复面里。
# DISPATCHABLE＝带 workflow_dispatch 的（dispatch 不受 paths 过滤）；
# DOC_IGNORED＝带 paths-ignore 的（纯文档推送不会触发它，等自然补覆盖是空等）。
DISPATCHABLE=""
DOC_IGNORED=""
for name in $GATE_WORKFLOWS; do
  wf="$repo_root/.github/workflows/${name}.yml"
  grep -q '^  workflow_dispatch:' "$wf" && DISPATCHABLE="$DISPATCHABLE $name"
  grep -q 'paths-ignore' "$wf" && DOC_IGNORED="$DOC_IGNORED $name"
done
# 取数面与自检面下沉 lib（批482）：主文件只留判据编排与输出渲染，行数留给扩展。
. "$ci_dir/lib/ci_fetch.sh"
# 渲染族（批547 按职责拆分）：红 run 的作业级点名与五芯片具名腿覆盖，主脚本只留
# 判据编排；函数体依赖上面的全局，调用时才解析。
. "$ci_dir/lib/ci_status_notes.sh"
. "$ci_dir/lib/ci_selftest.sh"
# 覆盖域自检（批546 按判据拆分，守 500 行硬线）：改动面 / 逐 workflow 缺口 /
# 未推送识别三族。编排仍在 ci_selftest.sh 的 self_test。
. "$ci_dir/lib/ci_selftest_cover.sh"
# 取数域自检（批564 按判据拆分，守 500 行硬线）：限额余量/重置时刻、软取数失败
# 原因、硬取数限流归因、runs 响应形状四族。
. "$ci_dir/lib/ci_selftest_fetch.sh"
# 卡点域自检（批572 按判据拆分）：未收口腿的时长与卡点渲染。
. "$ci_dir/lib/ci_selftest_stuck.sh"
# 注解域自检（批588 按判据拆分）：红作业 id、注解根因选择与渲染。
. "$ci_dir/lib/ci_selftest_ann.sh"
# 辅助判据编排（批575 按职责拆分，守 500 行硬线）：卡点/周程/发布面三面的调用
# 与合流；函数体依赖上面的全局，调用时才解析。
. "$ci_dir/lib/ci_status_aux.sh"
# 远端面（批569 按职责拆分，守 500 行硬线）：推送状态与三远端一致性。
. "$ci_dir/lib/ci_status_remote.sh"

# 取数/收口助手（批603 按职责下沉，守 500 行硬线）：补取记忆、文档面判定、
# workflow 触发面、逐 workflow 覆盖缺口与异常退出映射。定义仍在参数解析之前
# （`--self-test` 直接调用这些函数）。
. "$ci_dir/lib/ci_status_flow.sh"

# 辅助判据编排与合流已按职责下沉 lib/ci_status_aux.sh（批575）。

# 推送状态与三远端一致性已按职责下沉 lib/ci_status_remote.sh（批569）。

branch="dev/hubs-01"
repo="rockrobot3/rockrobot3"
head_override=""
# 五芯片具名腿校验默认开（批479）：默认关的门等于不存在——本仓已有"加了检查但
# 从不生效"的病形；--no-chips 只用于省匿名请求（60 次/小时）的应急场景。
chips=1
while [ $# -gt 0 ]; do
  case "$1" in
    --branch) branch="${2:?--branch 缺参数}"; shift 2 ;;
    --repo) repo="${2:?--repo 缺参数}"; shift 2 ;;
    --head) head_override="${2:?--head 缺参数}"; shift 2 ;;
    --no-chips) chips=0; shift ;;
    --self-test) self_test; exit $? ;;
    *)
      echo "用法: $0 [--branch <名>] [--repo <owner/name>] [--head <sha>] [--no-chips] [--self-test]" >&2
      exit 2
      ;;
  esac
done

qlocal=$(git rev-parse HEAD 2>/dev/null || true)
if [ -n "$head_override" ]; then
  # 取证模式：历史头须在本地对象库（提交时刻与改动面都靠它；浅克隆先 fetch）。
  if ! qlocal=$(git rev-parse --verify -q "${head_override}^{commit}"); then
    echo "ci-status: --head 指定的提交不在本地对象库（${head_override}）；先 fetch 再试" >&2
    exit 2
  fi
fi
head_state=""
rr3_remote_sha=""
if [ -n "$qlocal" ] && [ -z "$head_override" ]; then
  rr3_push=$(rr3_push_state "$qlocal" "$branch")
  head_state=${rr3_push%%:*}
  rr3_remote_sha=${rr3_push#*:}
fi
enc=$(python3 -c 'import sys,urllib.parse;print(urllib.parse.quote(sys.argv[1],safe=""))' "$branch")
hdr=(-H "Accept: application/vnd.github+json")
if [ -n "${GITHUB_TOKEN:-}" ]; then
  hdr+=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
fi

rr3_ok=0
if ! tmpd=$(mktemp -d "${TMPDIR:-/tmp}/rr3-ci-runs.XXXXXX"); then
  # 临时目录建不起来时先点名 TMPDIR（批543）：否则后续请求会把"写盘不可写"
  # 报成"网络或限流"，卡住时查错方向。
  printf 'ci-status: 无法创建临时目录（TMPDIR=%s），按未定计\n' "${TMPDIR:-/tmp}" >&2
  exit 2
fi
trap rr3_on_exit EXIT INT TERM
window="$tmpd/window.json"
if [ -n "$head_override" ]; then
  # 取证模式按头直查（批661）：历史头会滑出分支的最近 20 条窗口，按 branch 取数
  # 等于"拿今天的绿回答昨天的红"。head_sha 查询一次取该头全部 run。
  fetch_json "https://api.github.com/repos/${repo}/actions/runs?head_sha=${qlocal}&per_page=50" \
    "$window" window "$tmpd/window.hdr"
else
  fetch_json "https://api.github.com/repos/${repo}/actions/runs?branch=${enc}&per_page=20" \
    "$window" window "$tmpd/window.hdr"
fi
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
# 取证模式（--head）：窗口按头直查，缺席的流水线就是该头没跑——不得按分支补取
# 最新，否则会把今天的 run 混进历史头的结论（批663 实锤：探针头被染成 hosts 红）。
if [ -z "$head_override" ]; then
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
fi

if ! python3 "$verdict_py" --merge "${files[@]}" >"$tmpd/merged.json"; then
  echo "ci-status: 响应合并失败（见上）" >&2
  exit 2
fi
merged="$tmpd/merged.json"

# 本地头补取（批525，批536 改为逐 workflow 缺口驱动）：分支 runs 列表的索引在推送后
# 可能落后数分钟，窗口"看不见"刚起的 run。补取只在"提交 30 分钟内且逐 workflow 有
# 缺口"时触发，按 workflow 各补一条 per_page=1 再合并（四条每拍腿 + 按需的 buildroot）。
# 纯文档推送不会产生缺口：三条带 paths-ignore 的 workflow 缺席合法，gate 仍须有一条。
# 补取记忆（批529）：复核一轮仍缺就记 mtime，RETRY_TTL 内不再重复请求。
head_age=999999
if [ -n "$qlocal" ]; then
  head_ts=$(git log -1 --format=%ct "$qlocal" 2>/dev/null || echo 0)
  [ "${head_ts:-0}" -gt 0 ] && head_age=$(( $(date +%s) - head_ts ))
fi
retry_mark="${TMPDIR:-/tmp}/rr3-ci-gap-${qlocal}"
if rr3_cover_gaps "$merged"; then gaps_rc=0; else gaps_rc=2; fi
if [ -z "$head_override" ] && [ "$head_age" -lt 1800 ] && [ "$gaps_rc" -ne 0 ] \
  && [ "$head_state" != ahead ]; then
  if rr3_retry_fresh "$retry_mark"; then
    printf 'RETRY  本地头 %s 在 %ss 内已复核仍缺 %s，本轮跳过（省匿名限额）\n' \
      "${qlocal:0:7}" "$RETRY_TTL" "${rr3_gaps# }"
  else
    printf 'RETRY  本地头 %s 覆盖不全（缺 %s；提交 %s 分钟前），按 workflow 逐条复核\n' \
      "${qlocal:0:7}" "${rr3_gaps# }" "$((head_age / 60))"
    # 分支索引滞后兜底（批608）：`?branch=` 与 workflow+branch 端点实测滞后
    # 30min+，无过滤全局列表一次请求即可见本地头；先并进复核集，逐 workflow
    # 保留为兜底（全局 per_page=100 之外的极端窗口才需要）。
    fetch_global_runs "$tmpd/global-retry.json" "$branch" \
      || printf 'RETRY  全局复核取数失败（沿用窗口结果，原因见上）\n' >&2
    [ -s "$tmpd/global-retry.json" ] && files+=("$tmpd/global-retry.json")
    for name in $PER_PUSH_WORKFLOWS; do
      f="$tmpd/retry-${name}.json"
      fetch_json \
        "https://api.github.com/repos/${repo}/actions/workflows/${name}.yml/runs?branch=${enc}&per_page=1" \
        "$f" "${name}复核"
      files+=("$f")
    done
    # buildroot 缺口同样复核（批549）：它是白名单腿，只在触发面变更时跑，原先不在
    # 复核循环里——刚推送触达触发面时首取仍是旧头，文案说"逐条复核"却漏了这一条。
    # 只在确有该缺口时花这一次请求。
    case " $rr3_gaps " in
    *" buildroot "*)
      f="$tmpd/retry-buildroot.json"
      fetch_json \
        "https://api.github.com/repos/${repo}/actions/workflows/buildroot.yml/runs?branch=${enc}&per_page=1" \
        "$f" "buildroot复核"
      files+=("$f")
      ;;
    esac
    if python3 "$verdict_py" --merge "${files[@]}" >"$tmpd/merged2.json"; then
      merged="$tmpd/merged2.json"
      if rr3_cover_gaps "$merged"; then
        rm -f "$retry_mark"
      else
        : >"$retry_mark"
      fi
    else
      # 复核合并失败原先静默沿用首次结果：读者只看到旧缺口，却不知道为什么复核
      # 没生效（限流时的错误体正是这条路径，批551）。
      printf 'RETRY  复核响应合并失败（沿用首次结果，原因见上）\n' >&2
    fi
  fi
else
  rm -f "$retry_mark"
fi

# 作业级点名与五芯片具名腿覆盖的渲染已按职责下沉 lib/ci_status_notes.sh（批547）。

rc=0
# 未推送的本地头（批545）：没有 run 是必然，不是覆盖缺口；点名后跳过补取。
if [ "$head_state" = ahead ]; then
  printf 'UNPUSHED  本地头 %s 尚未推送到任何远端（跟踪引用在 %s）；本拍跳过补取，推送后再核\n' \
    "${qlocal:0:7}" "${rr3_remote_sha:0:7}"
fi
if [ -n "$head_override" ]; then
  python3 "$verdict_py" "$merged" "$qlocal" audit || rc=$?
else
  python3 "$verdict_py" "$merged" "$qlocal" || rc=$?
fi
# 限额余量（批484）：只用窗口响应的头，不额外请求；取数失败时先看这一行再怀疑网络。
rate_note "$tmpd/window.hdr"
if [ "$rc" -eq 1 ]; then
  rj_fail=0
  rj_undet=0
  red_jobs_note "$merged"
  # 红仅由取消作业构成 = 覆盖未发生：按未定计（rc=2），但仍不是绿（批471）。
  # 恢复面写全（批517 起，批519 改派生）：带 dispatch 的流水线可手动补覆盖，
  # dispatch 不走 paths 过滤；纯文档推送不会触发带 paths-ignore 的那几条，等自然
  # 补覆盖是空等。名单从工作流文件派生，新增腿不会漏（批518 hosts 即被漏过）。
  if [ "$rj_fail" -eq 0 ] && [ "$rj_undet" -eq 1 ]; then
    printf 'ci-status: 红仅来自取消作业（覆盖未发生）——按未定计；恢复面：对上面点名的流水线手动 dispatch（%s 均带 workflow_dispatch，不走 paths 过滤），或下一次触达其路径的推送（纯文档推送不会触发 %s）\n' \
      "${DISPATCHABLE# }" "${DOC_IGNORED# }"
    rc=2
  fi
fi
if [ "$chips" -eq 1 ]; then
  chip_rc=0
  chip_note "$merged" || chip_rc=$?
  if [ "$chip_rc" -ne 0 ] && [ "$rc" -eq 0 ]; then
    rc=2
  fi
fi
# 卡点/周程/发布面（批572/570/571；编排批575 下沉 lib/ci_status_aux.sh）：卡点行
# 只诊断；周程与发布面的红提到 rc=1、未定只把 0 提到 2。主脚本一次取回结论。
# 取证模式（--head）跳过：周程/发布面与具体头无关，混进来会把"该头的结论"染色。
if [ -z "$head_override" ]; then
  rr3_aux_checks "$merged" "$rc"
  rc=$rr3_aux_rc
fi
# 逐头覆盖缺口（批536）：半覆盖不得读成绿——某条每拍腿的最新 run 仍停在旧头，而自
# 该头以来的改动含非文档文件（paths-ignore 不应跳过它），说明本地头在这一条上没有
# 结论。解释文案按缺口族分开渲染（批549：buildroot 是白名单触发面，不能套文档
# 措辞）。只把 rc=0 提到未定；已有红（1）保持红，红比"缺覆盖"更具体。未推送的
# 本地头已由 UNPUSHED 点名，这里不再重复报缺口（批545）。取证模式（--head）不判
# 覆盖：历史头按当时的 paths 面运行，缺口是历史事实，不是本轮待补动作。
if [ -z "$head_override" ] && [ "$head_state" != ahead ] && ! rr3_cover_gaps "$merged"; then
  rr3_cover_note "${qlocal:0:7}" "$rr3_gaps"
  [ "$rc" -eq 0 ] && rc=2
fi
# 远端一致性（批568）：三远端同分支必须同指针。只把 rc=0 提到未定；已有红保持红。
# 取证模式跳过——--head 是历史头，与分支当前指针无关（批661）。
if [ -z "$head_override" ]; then
  rs=0
  rr3_remote_sync "$branch" || rs=$?
  if [ "$rs" -ne 0 ] && [ "$rc" -eq 0 ]; then
    rc=2
  fi
fi
rr3_ok=1
exit "$rc"
