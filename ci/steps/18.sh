#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# ⑱ 两轨启动参数对表步骤体（批498 接门）。
#
# 判据住 rock3-tools/ci/audit/two_track.py：出厂轨 S99rrd（`post-build.sh` 的 heredoc）与
# 发行版轨 `rrd.service` 的三参数（`--socket`/`--contracts`/`--profile`）、
# `RR3_REBOOT_OK=1`、`amixer -c Device sset PCM 100%` 必须同源；板级 drop-in
# （`boards/*/etc/systemd/system/rrd.service.d/*.conf`）不得重定义启动面（批506）；
# `--profile` 的装机名在仓内必须有 `rock3-profiles/<kind>/<名>`（ADR-0034；批507：同源≠都对）。
# 批469–476 的对表
# 是一次性人工动作——只改一边时流水线不红（buildroot 的镜像断言只核 S99rrd 自身
# 接线串，unit 侧无人对账），本步把 ADR-0013 的"两轨注入约定同源"变成每拍机判。
# 自检四例随本步执行（毫秒级），不另占 gate 步骤。

rr3_step_18() {
  if ! command -v python3 >/dev/null 2>&1; then
    printf 'SKIP  ⑱ python3 缺位——两轨对表不执行（CI runner 自带 python3）\n'
    return
  fi
  if ! python3 rock3-tools/ci/audit/two_track.py --self-test; then
    fail=1
  fi
  if ! python3 rock3-tools/ci/audit/two_track.py --root .; then
    fail=1
  fi
}
