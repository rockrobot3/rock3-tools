#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ci-status 巡检的渲染族（批547 从主脚本下沉）：红 run 的作业级点名与五芯片具名腿
# 覆盖的取数、渲染收在一处，主脚本只留判据编排与退出码收口。source 引入，不单独执行。
#
# 依赖主脚本在 source 后、调用前设好的全局（函数体在调用时解析，定义时不求值）：
#   verdict_py      判据脚本路径（lib/ci_verdict.py）
#   busy_py         卡点判据路径（lib/ci_busy.py，批572）
#   cache_py        缓存预算判据路径（lib/ci_cache.py，批694）
#   repo            owner/name
#   tmpd            本拍临时目录（响应落盘处）
#   qlocal          本地头 sha（CHIPS 旧头注记用）
#   fetch_json_soft 软取数（失败不退出，原因写 rr3_fetch_err）
#   red_jobs_note   向主脚本写 rj_fail/rj_undet（调用方先置初值）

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

# 红作业注解根因（批588）：job 日志需鉴权，check-run 注解是唯一匿名读通道。
# 只对真红作业取（取消作业的语义已在 RED-JOB 行说清，不再多烧限额）；每个 run
# 上限 3 个作业；取数失败打一行显形，但不改 red_jobs_note 的 rj_fail/rj_undet
# 判据——注解是诊断辅助，不是结论来源。
ann_hint_render() { # <workflow> <head7> <jobs.json>
  local rname=$1 rhead=$2 jf=$3 n=0 max=3 jname jid af hint
  while IFS=$'\t' read -r jname jid; do
    [ -n "$jid" ] || continue
    if [ "$n" -ge "$max" ]; then
      printf 'RED-HINT %s（head %s）：红作业超过 %s 个，注解只取前 %s 个\n' \
        "$rname" "$rhead" "$max" "$max"
      break
    fi
    af="$tmpd/ann-$jid.json"
    if ! fetch_json_soft \
      "https://api.github.com/repos/${repo}/check-runs/${jid}/annotations" "$af" array; then
      printf 'RED-HINT %s（head %s）：job %s 注解取数失败（%s）\n' \
        "$rname" "$rhead" "$jname" "${rr3_fetch_err:-未知}"
      n=$((n + 1))
      continue
    fi
    hint="$(python3 "$verdict_py" --ann-hint "$af" 2>/dev/null)"
    [ -n "$hint" ] && printf 'RED-HINT %s（head %s）：job %s 注解 %s\n' \
      "$rname" "$rhead" "$jname" "$hint"
    n=$((n + 1))
  done < <(python3 "$verdict_py" --red-job-ids "$jf" 2>/dev/null)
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
      printf 'RED-JOB  %s（head %s）：作业级取数失败（%s，未定）\n' \
        "$rname" "$rhead" "${rr3_fetch_err:-未知}"
      continue
    fi
    red_jobs_render "$rname" "$rhead" "$jf"
    ann_hint_render "$rname" "$rhead" "$jf"
    # 分类（批471）：区分"有真失败作业"与"只有取消"——后者覆盖未发生，不能算红。
    python3 "$verdict_py" --classify "$jf" >/dev/null 2>&1
    case $? in
      0) rj_fail=1 ;;
      2) rj_undet=1 ;;
      *) rj_fail=1 ;;
    esac
  done < <(python3 "$verdict_py" --red-runs "$merged" 2>/dev/null)
}

# 缓存预算（批694）：公开仓 `/actions/caches` 匿名可读，取一次打一行。判据与渲染
# 全部住 lib/ci_cache.py（纯函数 + 自检），本函数只管取数与失败显形。**只观测不改
# 退出码**——预算是容量事实，不是代码质量结论；把 10 GB 打满时 run 仍会是绿的，
# 这一行是唯一在场证据。取数失败明说"未知"，不静默省略。
cache_note() {
  if ! fetch_json_soft \
    "https://api.github.com/repos/${repo}/actions/caches?per_page=100" \
    "$tmpd/caches.json" caches; then
    printf 'CACHE  缓存预算取数失败（%s，未知）\n' "${rr3_fetch_err:-未知}"
    return 0
  fi
  python3 "$cache_py" "$tmpd/caches.json" \
    || printf 'CACHE  缓存响应不可解析（预算未知）\n'
  return 0
}

# 判决与增益信息（批664 从主脚本下沉）：verdict → 限额余量 → 红作业/注解 →
# 五芯片具名腿。正常巡检与取证模式（audit=1）共用同一份判决/渲染，避免两套
# 逻辑分叉；`chips` 全局由主脚本按 --no-chips 置。返回 0/1/2。
rr3_verdict_report() { # <merged.json> <sha> [audit]
  local merged=$1 sha=$2 audit=${3:-0} rc=0 rj_fail rj_undet chip_rc
  if [ "$audit" = 1 ]; then
    python3 "$verdict_py" "$merged" "$sha" audit || rc=$?
  else
    python3 "$verdict_py" "$merged" "$sha" || rc=$?
  fi
  # 限额余量（批484）：只用窗口响应的头，不额外请求；失败时先看这一行再怀疑网络。
  rate_note "$tmpd/window.hdr"
  # 缓存预算（批694）：打满 10 GB 后新缓存静默写入失败、构建退化为冷编而 run 仍绿，
  # 唯一症状是"这拍突然慢了"——每拍打一行，让预算成为可读数字而不是事后推断。
  cache_note
  if [ "$rc" -eq 1 ]; then
    rj_fail=0
    rj_undet=0
    red_jobs_note "$merged"
    # 红仅由取消作业构成 = 覆盖未发生：按未定计（rc=2），但仍不是绿（批471）。
    # 恢复面写全（批517 起，批519 改派生）：带 dispatch 的流水线可手动补覆盖，
    # dispatch 不走 paths 过滤；纯文档推送不会触发带 paths-ignore 的那几条，等
    # 自然补覆盖是空等。名单从工作流文件派生，新增腿不会漏（批518 hosts 即被漏过）。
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
  return "$rc"
}

# 五芯片具名腿实测校验（批479）：run 绿只证明"跑过的都绿"，不证明"该跑的腿都
# 跑了"——腿被 `if:` 或改名静默跳过时 platforms 仍可 success。按显示名前缀配对
# （判据住 ci_verdict.chip_legs），缺一条即未定。取数失败同样未定，绝不读成绿。
chip_note() { # <merged.json>；缺腿/取不到数返回 2
  local merged=$1 rid out st crc=0 phead caveat=""
  rid=$(python3 "$verdict_py" --latest-id platforms "$merged" 2>/dev/null)
  st=$(python3 "$verdict_py" --latest-status platforms "$merged" 2>/dev/null)
  if [ -z "$rid" ]; then
    printf 'CHIPS  未见 platforms run（未定）\n'
    return 2
  fi
  if ! fetch_json_soft \
    "https://api.github.com/repos/${repo}/actions/runs/${rid}/jobs?per_page=50" \
    "$tmpd/chip-jobs.json"; then
    printf 'CHIPS  platforms 作业取数失败（%s，未定）\n' "${rr3_fetch_err:-未知}"
    return 2
  fi
  # 作业尚未展开（批530）：刚起的 run 的 jobs 列表为空，逐腿配对会把五条腿全报
  # MISSING——"还没展开"不是"腿没跑"（一次刚起的 run 曾假报覆盖缺失）。只有 run
  # 已收口或作业已经出现，缺腿才是真缺；收口后零作业属异常，照旧按缺腿计。
  if [ "$st" != "completed" ] && python3 -c \
    'import json,sys;sys.exit(0 if not json.load(open(sys.argv[1])).get("jobs") else 1)' \
    "$tmpd/chip-jobs.json"; then
    printf 'CHIPS  五芯片具名腿尚未展开（run status=%s，作业列表为空），覆盖未定\n' \
      "${st:-未知}"
    return 2
  fi
  out=$(python3 "$verdict_py" --chip-legs "$tmpd/chip-jobs.json" 2>&1) || crc=$?
  # 读数归属（批537）：腿覆盖证明的是"该 run 的头"，不是本地头。paths-ignore 会在
  # 纯文档推送时合法跳过平台腿，故不因此改退出码（COVER 已按改动面判）；但读数
  # 必须标明旧头，免得把旧头的 5/5 当成新头覆盖。
  phead=$(python3 "$verdict_py" --latest-head platforms "$merged" 2>/dev/null)
  if [ -n "$qlocal" ] && [ -n "$phead" ] && [ "$phead" != "$qlocal" ]; then
    caveat="（最新 run 在旧头 ${phead:0:7}，不代表本地头 ${qlocal:0:7}）"
  fi
  printf 'CHIPS  %s%s\n' "$(printf '%s\n' "$out" | head -1)" "$caveat"
  # 最慢腿耗时（批486）：platforms 墙钟由它决定；用同一份 jobs 响应，零额外请求。
  slow=$(python3 "$verdict_py" --slow-job "$tmpd/chip-jobs.json" 2>/dev/null)
  [ -n "$slow" ] && printf 'SLOW  最慢腿 %s\n' "$slow"
  if [ "$crc" -ne 0 ]; then
    printf '%s\n' "$out" | sed -n '2,6p'
    printf 'ci-status: 五芯片覆盖缺失（该跑的腿没跑）——按未定计\n'
    return 2
  fi
  return 0
}

# 覆盖缺口的解释（批549）：缺口分两族，原因不同不能共用一句——buildroot 是
# paths 白名单（改动触达其触发面才该跑），其余每拍腿以文档过滤为界。纯渲染，
# 判据与缺口名集仍由 rr3_cover_gaps 产出。
rr3_cover_note() { # <本地头7> <缺口名集>
  local q=$1 gaps=$2 w rest=""
  for w in $gaps; do
    [ "$w" = buildroot ] && continue
    rest="$rest $w"
  done
  case " $gaps " in
  *" buildroot "*)
    printf 'COVER  本地头 %s 缺 buildroot 的 run（改动触达其 paths 触发面），覆盖未定\n' "$q"
    ;;
  esac
  if [ -n "$rest" ]; then
    printf 'COVER  本地头 %s 缺 %s 的 run（自各自最新头以来的改动含非文档文件，paths-ignore 不应跳过），覆盖未定\n' \
      "$q" "${rest# }"
  fi
  return 0
}

# 卡点候选（批572）：未收口且超过阈值的腿里跳过 platforms——它的卡点已由 SLOW 行
# 点名（同一份 jobs 响应），重复取数是白烧限额。输出首行 name\tid\thead\tage。
stuck_pick() { # <merged.json> <阈值分钟>
  python3 "$busy_py" --stuck "$2" "$1" 2>/dev/null \
    | awk -F '\t' '$1 != "platforms" { print; exit }'
}

# 卡点渲染（批572）：五元组 job/step/age/pending/queued 的纯渲染，自检直接喂夹具。
stuck_render() { # <name> <head7> <run_age> <busy 五元组>
  local name=$1 head=$2 age=$3 busy=$4 j s a p q
  IFS=$'\x1f' read -r j s a p q <<<"$busy"
  if [ -z "$j" ]; then
    printf 'STUCK  %s（head %s，已运行 %sm）：无在跑作业（未完成 %s 个，%s 个排队）——看 runner 容量或作业列表尚未展开\n' \
      "$name" "$head" "$age" "${p:-?}" "${q:-?}"
    return 0
  fi
  if [ -z "$s" ]; then
    printf 'STUCK  %s（head %s，已运行 %sm）：job %s 无进行中步骤（收尾中）；未完成 %s 个（%s 个排队）\n' \
      "$name" "$head" "$age" "$j" "$p" "$q"
    return 0
  fi
  printf 'STUCK  %s（head %s，已运行 %sm）：job %s 步骤 "%s" 已运行 %sm；未完成 %s 个（%s 个排队）\n' \
    "$name" "$head" "$age" "$j" "$s" "${a:--}" "$p" "$q"
}

# 未收口腿的卡点（批572）：platforms 已由 SLOW 覆盖；其余每拍腿超过 STUCK_MIN 时
# 单取一次作业列表，点名在跑作业与当前步骤——"卡在哪"不必再翻 run 页面。取数失败
# 只打印原因，不改退出码（该腿未收口已由 verdict 计未定）。
stuck_note() { # <merged.json> <阈值分钟>
  local merged=$1 min=$2 row name rid head age jf out
  row=$(stuck_pick "$merged" "$min")
  [ -n "$row" ] || return 0
  IFS=$'\t' read -r name rid head age <<<"$row"
  jf="$tmpd/stuck-jobs.json"
  if ! fetch_json_soft \
    "https://api.github.com/repos/${repo}/actions/runs/${rid}/jobs?per_page=50" "$jf"; then
    printf 'STUCK  %s（head %s，已运行 %sm）：作业取数失败（%s，未定）\n' \
      "$name" "$head" "$age" "${rr3_fetch_err:-未知}"
    return 0
  fi
  out=$(python3 "$busy_py" --busy-job "$jf" 2>&1) || {
    printf 'STUCK  %s（head %s，已运行 %sm）：作业响应不可解析（%s）\n' \
      "$name" "$head" "$age" "$out"
    return 0
  }
  if [ -z "$out" ]; then
    printf 'STUCK  %s（head %s，已运行 %sm）：作业列表无未完成项（尚未展开），覆盖未定\n' \
      "$name" "$head" "$age"
    return 0
  fi
  stuck_render "$name" "$head" "$age" "$out"
}
