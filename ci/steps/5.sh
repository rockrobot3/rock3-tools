# SPDX-License-Identifier: Apache-2.0
# ⑤ 文档门步骤体（空文档 / 相对断链 / 导航漏链 / 散落 md：rock3-docs/ 根只留三件、rock3-docs/ 外只留 README；
# 列表打空即门禁失效）。由 check.sh 在启动段 source；函数读写入口的全局 fail via run。
#
# 2026-11-27 批134：check_docs（62 行）与 check_docs_selftest（52 行）按判据拆组——
# 链接/导航/散落三组各一函数，自检夹具与断言提到文件作用域（可被两组自检共用）。

# —— 文档门三组判据（fail 面写入调用方给的 bad 文件）——

# 单个 md 的链接目标（`](...)` 里的相对路径）：剥码走**单点** `audit/md_prose.py`
# ——围栏代码块整段、行内代码按等长反引号配对（**可跨行**）后再取链接；逐行 sed
# 看不到上一行的开引号，会把跨行代码里的 `](...)` 当成链接误报（批454 实测；
# 批445 只修了单行代码）。外链/锚点/绝对路径排除口径与原实现一致。
doc_link_targets() { # <md>
  local py
  py="$(cd "$(dirname "${BASH_SOURCE[0]}")/../audit" 2>/dev/null && pwd)/md_prose.py"
  if ! command -v python3 >/dev/null 2>&1; then
    printf 'doc_link_targets: python3 缺位——剥码单点不执行（fail-closed）\n' >&2
    return 1
  fi
  if [ ! -f "$py" ]; then
    printf 'doc_link_targets: 缺剥码单点 %s（fail-closed）\n' "$py" >&2
    return 1
  fi
  python3 "$py" --links "$1"
}

# 空文档 + 相对断链：每个追踪 md 的 `](目标)` 逐个按所在目录解析，排除外链与锚点。
docs_links() {
  local list="$1" bad="$2" f d l
  while IFS= read -r f; do
    [ -s "$f" ] || printf '空文档  %s\n' "$f" >> "$bad"
    d="$(dirname "$f")"
    while IFS= read -r l; do
      [ -e "$d/$l" ] || printf '断链    %s -> %s\n' "$f" "$l" >> "$bad"
    done < <(doc_link_targets "$f")
  done < "$list"
}

# 导航覆盖：把 rock3-docs/README.md 里的相对链接按 rock3-docs/ 归一成仓根路径后，逐个 README 对号。
# 本索引住在 rock3-docs/ 下，链接里的 `../` 只可能出现在开头，故一次折叠即够。
docs_nav() {
  local list="$1" bad="$2" nav f l
  nav="$(mktemp)" || return 1
  while IFS= read -r l; do
    printf '%s\n' "rock3-docs/$l" | sed 's#^rock3-docs/\./##; s#^rock3-docs/\.\./##' >> "$nav"
  done < <(doc_link_targets rock3-docs/README.md)
  if [ ! -s "$nav" ]; then
    printf 'FAIL  ⑤ 导航链接列表打空（rock3-docs/README.md 读不到链接属门禁失效，不放行）\n'
    rm -f "$nav"
    return 1
  fi
  while IFS= read -r f; do
    case "$f" in
      *README.md) [ "$f" = "rock3-docs/README.md" ] || grep -qxF "$f" "$nav" \
                    || printf '导航漏链  %s\n' "$f" >> "$bad" ;;
    esac
  done < "$list"
  rm -f "$nav"
}

# 散落面：第四判据（2026-11-25 批46）rock3-docs/ 之外每目录至多一份 md 且必须是 README.md；
# 第五判据（2026-11-27 批59）rock3-docs/ 根只允许索引与实况三件。豁免两类：rock3-base/os/
# （Buildroot 外部树与板卡笔记随外树布局走）、仓根 README_zh.md（开源双语说明）。
docs_scatter() {
  local list="$1" bad="$2" f
  while IFS= read -r f; do
    case "$f" in
      rock3-docs/*/*) continue ;;
      rock3-docs/*)
        case "$(basename "$f")" in
          README.md|status.md|status-history.md) ;;
          *) printf '散落文档  %s\n' "$f" >> "$bad" ;;
        esac
        continue ;;
      rock3-base/os/*) continue ;;
    esac
    case "$(basename "$f")" in
      README.md) ;;
      README_zh.md) [ "$(dirname "$f")" = "." ] \
                      || printf '散落文档  %s\n' "$f" >> "$bad" ;;
      *) printf '散落文档  %s\n' "$f" >> "$bad" ;;
    esac
  done < "$list"
}

# 敞口表 ↔ 分类视图对表（批697）：同一事实的两处手写已漂过两次（status.md 自述
# 批576/批580）。表加机读状态列后，视图名单必须与它逐号相等；双向差集都点名。
# 夹具仓没有 rock3-docs/docs-rock/status.md 即跳过——自检不为此再造一份真值。
docs_status_view() {
  local py
  py="$(cd "$(dirname "${BASH_SOURCE[0]}")/../audit" 2>/dev/null && pwd)/status_view.py"
  if [ ! -f "$py" ]; then
    printf 'FAIL  ⑤ 敞口表对表脚本缺位（%s，门禁失效，不放行）\n' "$py"
    return 1
  fi
  [ -f rock3-docs/docs-rock/status.md ] || return 0
  python3 "$py" rock3-docs/docs-rock/status.md
}

check_docs() {
  local list bad rc=0
  list="$(mktemp)" || return 1; bad="$(mktemp)" || return 1
  git -c core.quotepath=false ls-files '*.md' > "$list" || true
  if [ ! -s "$list" ]; then
    printf 'FAIL  ⑤ md 列表打空（ls-files 无结果属门禁失效，不放行）\n'
    rm -f "$list" "$bad"; return 1
  fi
  docs_links "$list" "$bad"
  docs_nav "$list" "$bad" || { rm -f "$list" "$bad"; return 1; }
  docs_scatter "$list" "$bad"
  docs_status_view || rc=1
  if [ -s "$bad" ]; then cat "$bad"; rc=1; fi
  rm -f "$list" "$bad"
  return "$rc"
}

rr3_step_5() {
  run check_docs
}

# —— 自检（夹具仓，判据腐化先在这里红）——
# 自检夹具：建一个最小 git 仓（rock3-docs/README.md + rock3-docs/sub/a.md），回显目录。
rr3_docs_case() {
  local td="$1" name="$2" d
  d="$td/$name"
  mkdir -p "$d/docs/sub" || return 1
  ( cd "$d" && git init -q . ) || return 1
  printf '# 索引\n\n[a](sub/a.md)\n' > "$d/docs/README.md"
  printf '# A\n' > "$d/docs/sub/a.md"
  printf '%s\n' "$d"
}

# 跑一次 check_docs 并对结论/点名断言：<root> <目录> <期望rc> <点名子串> <标签>。
rr3_docs_expect() {
  local root="$1" dir="$2" want="$3" needle="$4" label="$5" rc out
  rc=0
  out="$( ( cd "$dir" && . "$root/5.sh" && check_docs ) 2>&1 )" || rc=$?
  rc="${rc:-0}"
  if { [ "$want" = 0 ] && [ "$rc" -eq 0 ]; } \
     || { [ "$want" = 1 ] && [ "$rc" -ne 0 ] && printf '%s' "$out" | grep -qF "$needle"; }; then
    echo "PASS  ⑤ 自检：${label}"
    return 0
  fi
  echo "FAIL  ⑤ 自检：${label}（rc=${rc}）: $(printf '%s' "$out" | head -2 | tr '\n' ' ')" >&2
  return 1
}

# 核心三判据六例：好档 / 空文档 / 断链 / 导航漏链 / docs 外散落 / docs 根散落。
docs_selftest_core() {
  local root="$1" td="$2" ok=1
  rr3_docs_case "$td" good >/dev/null && ( cd "$td/good" && git add -A ) \
    && rr3_docs_expect "$root" "$td/good" 0 "" "好档通过" || ok=0
  rr3_docs_case "$td" empty >/dev/null && : > "$td/empty/docs/sub/empty.md" \
    && ( cd "$td/empty" && git add -A ) \
    && rr3_docs_expect "$root" "$td/empty" 1 "空文档" "空文档即红" || ok=0
  rr3_docs_case "$td" broken >/dev/null && printf '[x](missing.md)\n' > "$td/broken/docs/sub/b.md" \
    && ( cd "$td/broken" && git add -A ) \
    && rr3_docs_expect "$root" "$td/broken" 1 "断链" "断链即红" || ok=0
  # 代码块/行内代码里的 `](...)` 渲染面不是链接（回执取证常这么写），不得误红。
  rr3_docs_case "$td" code >/dev/null && printf '%s\n' \
    '[ok](a.md)' '' '```' '[fence](missing-fence.md)' '```' \
    '行内 `[inline](missing-inline.md)` 是证据引用' \
    '跨行 `开始' \
    '[multi](missing-multi.md)' \
    '结束` 仍放行' \
    > "$td/code/docs/sub/code.md" \
    && ( cd "$td/code" && git add -A ) \
    && rr3_docs_expect "$root" "$td/code" 0 "" "代码块/行内（含跨行）的字面链接不算断链" || ok=0
  rr3_docs_case "$td" nav >/dev/null && printf '# Sub\n' > "$td/nav/docs/sub/README.md" \
    && ( cd "$td/nav" && git add -A ) \
    && rr3_docs_expect "$root" "$td/nav" 1 "导航漏链" "导航漏链即红" || ok=0
  rr3_docs_case "$td" scatter >/dev/null && mkdir -p "$td/scatter/tools" \
    && printf '# 笔记\n' > "$td/scatter/tools/notes.md" \
    && ( cd "$td/scatter" && git add -A ) \
    && rr3_docs_expect "$root" "$td/scatter" 1 "散落文档" "rock3-docs/ 外散落 md 即红" || ok=0
  rr3_docs_case "$td" droot >/dev/null && printf '# 笔记\n' > "$td/droot/docs/notes.md" \
    && ( cd "$td/droot" && git add -A ) \
    && rr3_docs_expect "$root" "$td/droot" 1 "散落文档" "rock3-docs/ 根散落 md 即红" || ok=0
  [ "$ok" -eq 1 ]
}

# 豁免三例：rock3-docs/docs-rock/status.md / rock3-base/os 板卡笔记 / 仓根 README_zh.md 必须放行。
# ⑤-s 的机读最小夹具：敞口表一行 + 视图名单。夹具必须与真文件同形——⑤-s 是
# fail-closed 的（视图段缺即红），"随便写一行 status.md"不再能当豁免样本用。
rr3_dstat_fixture() { # <目标文件> <视图名单行（反引号内编号）>
  {
    printf '| # | 无法收口的项 | 缺的证据 | 现状与后果 | 状态 |\n'
    printf '|---|---|---|---|---|\n'
    printf '| 1 | x | y | z | 结项 |\n\n'
    printf -- '- **已结项/已注销**：%s\n\n' "$2"
    printf -- '- **欠硬件载体**：无。\n'
  } >"$1"
}

docs_selftest_exempt() {
  local root="$1" td="$2" ok=1
  rr3_docs_case "$td" dstat >/dev/null \
    && mkdir -p "$td/dstat/docs/docs-rock" \
    && rr3_dstat_fixture "$td/dstat/docs/docs-rock/status.md" '`#1`' \
    && ( cd "$td/dstat" && git add -A ) \
    && rr3_docs_expect "$root" "$td/dstat" 0 "" "rock3-docs/docs-rock/status.md 豁免通过" || ok=0
  # ⑤-s 负例（批697）：视图多列一个编号即红——判据不是装饰，夹具与真文件同形。
  rr3_docs_case "$td" dstat-bad >/dev/null \
    && mkdir -p "$td/dstat-bad/docs/docs-rock" \
    && rr3_dstat_fixture "$td/dstat-bad/docs/docs-rock/status.md" '`#1`/`#2`' \
    && ( cd "$td/dstat-bad" && git add -A ) \
    && rr3_docs_expect "$root" "$td/dstat-bad" 1 "敞口表与分类视图不一致" \
      "status.md 视图漂移即红" || ok=0
  rr3_docs_case "$td" exempt >/dev/null && mkdir -p "$td/exempt/base/os/boards" \
    && printf '# 板卡\n' > "$td/exempt/base/os/boards/pi.md" \
    && ( cd "$td/exempt" && git add -A ) \
    && rr3_docs_expect "$root" "$td/exempt" 0 "" "rock3-base/os 豁免通过" || ok=0
  rr3_docs_case "$td" zh >/dev/null && printf '# zh\n' > "$td/zh/README_zh.md" \
    && ( cd "$td/zh" && git add -A ) \
    && rr3_docs_expect "$root" "$td/zh" 0 "" "仓根 README_zh 豁免通过" || ok=0
  [ "$ok" -eq 1 ]
}

# 自检总入口：十一例（核心七 + 豁免四：status.md 豁免 / 视图漂移负例 / base-os / README_zh），
# 任一红即红。调用方见 rock3-tools/ci/platform/docs_gate_selftest.sh。
check_docs_selftest() {
  local root td ok=1
  root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)" || return 1
  td="$(mktemp -d)" || return 1
  docs_selftest_core "$root" "$td" || ok=0
  docs_selftest_exempt "$root" "$td" || ok=0
  rm -rf "$td"
  [ "$ok" -eq 1 ]
}
