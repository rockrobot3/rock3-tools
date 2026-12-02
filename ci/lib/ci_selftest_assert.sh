#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ci-status 自检通用断言助手（批604 自 ci_selftest.sh 按职责下沉）：各判据面的
# 退出码与输出断言、打印。source 引入，不单独执行。
#
# 依赖自检入口的全局：verdict_py、st_head、st_fail；夹具目录由调用方传入。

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

st_slow() { # 名称 期望子串|- 夹具（最慢作业耗时，批486；"-" = 期望无输出）
  local out
  out=$(python3 "$verdict_py" --slow-job "$3" 2>&1)
  if [ "$2" = "-" ]; then
    if [ -z "$out" ]; then
      printf 'PASS  self-test/%s\n' "$1"
    else
      printf 'FAIL  self-test/%s（期望空，实得 "%s"）\n' "$1" "$out"
      st_fail=1
    fi
    return 0
  fi
  case "$out" in
    *"$2"*) printf 'PASS  self-test/%s\n' "$1" ;;
    *) printf 'FAIL  self-test/%s（实得 "%s"）\n' "$1" "$out"; st_fail=1 ;;
  esac
}

# 未收口标记的反例面（批526）：全收口的夹具不得带"未收口"字样。
st_slow_not() { # 名称 不应出现的子串 夹具
  local out
  out=$(python3 "$verdict_py" --slow-job "$3" 2>&1)
  case "$out" in
    *"$2"*) printf 'FAIL  self-test/%s（不该出现 "%s"：%s）\n' "$1" "$2" "$out"; st_fail=1 ;;
    *) printf 'PASS  self-test/%s\n' "$1" ;;
  esac
}

# 最新 run 状态（批530）：未收口 + 零作业 与 真缺腿 的分界靠它。
st_status() { # 名称 workflow 期望 夹具
  local out
  out=$(python3 "$verdict_py" --latest-status "$2" "$4" 2>&1)
  if [ "$out" = "$3" ]; then
    printf 'PASS  self-test/%s\n' "$1"
  else
    printf 'FAIL  self-test/%s（期望 %s，实得 "%s"）\n' "$1" "$3" "$out"
    st_fail=1
  fi
}

# 未收口状态注记（批534）：queued 必须点名"runner 未分配"；in_progress 不刷这行字
# （在跑看 SLOW，排队看容量，两种卡法不同形）。"-" = 期望输出里没有排队注记。
st_verdict_note() { # 名称 期望子串|- 夹具
  local out
  out=$(python3 "$verdict_py" "$3" "$st_head" 2>&1)
  if [ "$2" = "-" ]; then
    case "$out" in
      *queued*) printf 'FAIL  self-test/%s（不该出现排队注记：%s）\n' "$1" "$out"; st_fail=1 ;;
      *) printf 'PASS  self-test/%s\n' "$1" ;;
    esac
    return 0
  fi
  case "$out" in
    *"$2"*) printf 'PASS  self-test/%s\n' "$1" ;;
    *) printf 'FAIL  self-test/%s（实得 "%s"）\n' "$1" "$out"; st_fail=1 ;;
  esac
}

# 最新 run 的 head（批536）：逐 workflow 判"本地头有没有留下 run"，取代数总数——
# 索引按 workflow 分别滞后，总数非零会把半覆盖读成覆盖。
st_latest_head() { # 名称 workflow 期望 夹具
  local out
  out=$(python3 "$verdict_py" --latest-head "$2" "$4" 2>&1)
  if [ "$out" = "$3" ]; then
    printf 'PASS  self-test/%s\n' "$1"
  else
    printf 'FAIL  self-test/%s（期望 %s，实得 "%s"）\n' "$1" "$3" "$out"
    st_fail=1
  fi
}
