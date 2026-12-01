#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# 巡检的"远端面"（批569 从主脚本按职责拆出，守 500 行硬线）：本地头是否已推送、
# 三远端指针是否同哈希。只读本地跟踪引用与 git 协议 ls-remote，不占 REST 限额。
# source 引入，不单独执行。
#
# 依赖主脚本的全局：repo_root（仓根）。函数体在调用时解析。

# 本地头是否已推送（批545）：Actions 只为已推送的提交建 run；本地 HEAD 领先全部
# 远端跟踪引用时，"尚无 run"的真相是"未推送"，按 workflow 补取纯属白烧限额。用
# refs/remotes/*/<branch> 判（不触网）：任一等于 HEAD 即已推送；全在旧头 → ahead；
# 无跟踪引用 → unknown（不能武断说未推送）。输出 `<state>:<远端头>`——状态与头一起
# 走 stdout，调用方一次命令替换取全（函数内赋值出不了子 shell）。
rr3_push_state() { # <sha> <branch>
  local ref sha found=0 base=""
  while read -r ref; do
    [ -n "$ref" ] || continue
    found=1
    sha=$(git -C "$repo_root" rev-parse --verify -q "$ref" 2>/dev/null) || continue
    [ -n "$base" ] || base=$sha
    [ "$sha" = "$1" ] && { printf 'pushed:%s' "$1"; return 0; }
  done < <(git -C "$repo_root" for-each-ref --format='%(refname)' "refs/remotes/*/$2" 2>/dev/null)
  if [ "$found" -eq 1 ]; then printf 'ahead:%s' "$base"; else printf 'unknown:'; fi
}

# 远端指针一致性（批568）：铁律要求每批推送 origin/github/gitcode 三远端并核三指针，
# 此前靠手工 `ls-remote`。本函数把这一步并进巡检（git 协议，不占 REST 限额）：
# 0 = 可核远端同哈希（或均未配置）；2 = 不一致、分支缺失或某远端不可达（未定）。
# 未配置的远端跳过——浅克隆/单远端工作区不该被判红。
rr3_remote_sync() { # <branch>
  local b=$1 r h first="" bad=0 out=""
  for r in origin github gitcode; do
    git -C "$repo_root" remote get-url "$r" >/dev/null 2>&1 || continue
    if ! h=$(git -C "$repo_root" ls-remote "$r" "refs/heads/$b" 2>/dev/null); then
      out="$out $r=不可达"
      bad=1
      continue
    fi
    h=$(printf '%s' "$h" | cut -f1)
    if [ -z "$h" ]; then
      out="$out $r=缺分支"
      bad=1
      continue
    fi
    out="$out $r=${h:0:7}"
    if [ -z "$first" ]; then
      first=$h
    elif [ "$h" != "$first" ]; then
      bad=1
    fi
  done
  if [ -z "$first" ]; then
    printf 'REMOTE  无可核远端（origin/github/gitcode 均未配置）——跳过\n'
    return 0
  fi
  if [ "$bad" -ne 0 ]; then
    printf 'REMOTE  远端指针不一致：%s\n' "${out# }"
    return 2
  fi
  printf 'REMOTE  三远端同哈希：%s\n' "${out# }"
  return 0
}
