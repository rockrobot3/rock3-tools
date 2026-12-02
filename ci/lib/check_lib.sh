#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# check.sh 的通用助手（批593 自入口按职责下沉，守 500 行硬线）：PASS/FAIL 渲染、
# CI 注解、测试步 fail-open 封死与 module.toml lang 读取。source 引入，不单独执行；
# 依赖入口设置的 fail/tmpout 全局（调用时解析）。
step() { printf '\n=== %s ===\n' "$1"; }

# 只看退出码的步骤（供 ① 使用）。
run() {
  if "$@"; then
    printf 'PASS  %s\n' "$*"
  else
    printf 'FAIL  %s\n' "$*"
    ci_note "$*"
    fail=1
  fi
}

# CI 注解（仅 GitHub Actions）：失败命令与测试首现场压成单行——job 日志匿名
# 不可读，注解是公开取数面；只靠工作流侧 tail 会把真因挤出 900 字符上限。
ci_note() {
  [ "${GITHUB_ACTIONS:-}" = "true" ] || return 0
  local why=""
  if [ -s "$tmpout" ]; then
    why=$(grep -aE '^test .* FAILED|panicked at|^error(\[|:)|ASR 失败|轮次 ' "$tmpout" 2>/dev/null \
            | tail -6 | tr '\n' ' ')
  fi
  printf '::error title=check.sh::FAIL %s%s\n' "$*" "${why:+ —— $why}"
}

# 跑测试的步骤：cargo 退出码为首要信号；退出码 0 时还须同时出现行首的
# "running N tests"（N≥1）与 "test result: ok. N passed"（N≥1）才判 PASS，
# 封死空过滤器/测试集丢失、以及仅凭一行仿造文本蒙混过关的 fail-open。
# 全量输出经 tee 实时流给操作者，同时落盘临时文件供 grep，不吞日志。
run_tests() {
  if ! "$@" 2>&1 | tee "$tmpout"; then
    printf 'FAIL  %s\n' "$*"
    ci_note "$*"
    fail=1
    return
  fi
  if ! grep -qE '^running [1-9][0-9]* tests?' "$tmpout" \
     || ! grep -qE '^test result: ok\. [1-9][0-9]* passed' "$tmpout"; then
    printf 'FAIL  %s ——命令成功但 0 个测试通过（过滤器打空或测试集丢失），视为门禁失效\n' "$*"
    ci_note "$*（0 个测试通过）"
    fail=1
    return
  fi
  printf 'PASS  %s\n' "$*"
}

# 模块语言数据源（读 module.toml `manifest.lang`；schema 必填 + 枚举 rust，contract
# 钉死 schema.rs；python 语言面随 ADR-0016 裁定 3 退役，批338）。⑦-c 件形与 ⑧-a 的
# **唯一判据数据源**——门内零零件名硬编码（0.0.5 批M MC-10 L-2，承 R-8：architecture
# §13"⑦-c 仍留两处 if rr3-brain"收编；参数 = module.toml 路径，供 ⑦-c/$mod 与
# ⑧-a/$mod_dir 两处共用同一真值）。
mod_lang() {
  grep -m1 -E '^lang[[:space:]]*=' "$1" 2>/dev/null | sed -E 's/.*"([^"]*)".*/\1/'
}
