#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# sim-assemble.sh —— D9 装配演练的构建 + 运行入口（CI 与本地同一脚本）。
# 构建 rrd / rr3-ctl / rr3-sim / 六个 Rust 模块，然后 `rr3-sim --profile
# rock3-profiles/variants/distro.toml`：装配单驱动 rrd 装配链正门 boot 全部 face 模块，
# 判据 = 六模块真进程全 running + `denied_publish = 0`（D9 验收）。
set -eu -o pipefail
REPO_ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$REPO_ROOT"

echo "== 构建 rrd + rr3-ctl + rr3-sim =="
( cd rock3-base/runtime && cargo build --locked -q -p rrd )
cargo build --locked -q --manifest-path rock3-tools/cli/rr3-ctl/Cargo.toml
cargo build --locked -q --manifest-path rock3-tools/sim/rr3-sim/Cargo.toml

echo "== 构建 6 个 Rust 模块 =="
for m in rr3-act rr3-sense rr3-power rr3-connect rr3-interact rr3-brain; do
        cargo build --locked -q --manifest-path "rock3-modules/$m/Cargo.toml"
done

echo "== rr3-sim --profile（装配单驱动 boot，六模块真进程）=="
# 产物落点随仓根 target-dir（源码区外）：cargo run 复用同一 target-dir，
# 不写死 `<crate>/target`（写死会因产物不在源码区而误报缺件）。
exec cargo run --locked -q --manifest-path rock3-tools/sim/rr3-sim/Cargo.toml -- --profile rock3-profiles/variants/distro.toml
