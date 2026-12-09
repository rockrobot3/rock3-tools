#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# sim-chain.sh —— 0.0.6 批F4 全链闭环演练的构建 + 运行入口（CI 与本地同一脚本）。
# 构建 rrd / rr3-ctl / rr3-sim + 全链四模块（sense/interact/brain/act），然后
# `rr3-sim --chain`：采集→意图→判向→转向→表情六真进程 mock 闭环，判据 = 总线
# 观察者取证（vad_start 携 doa → servo/state 落角）+ 三段日志留痕（对话轮完成
# actions=1 / tts talk 挂起 / intent servo 落角）+ denied_publish = 0（§5.2
# 判据 10 的 sim 档，R9 采购前档，不充当真件收口证据）。
set -eu -o pipefail
REPO_ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$REPO_ROOT"

echo "== 构建 rrd + rr3-ctl + rr3-sim =="
( cd rock3-base/runtime && cargo build --locked -q -p rrd )
cargo build --locked -q --manifest-path rock3-tools/cli/rr3-ctl/Cargo.toml
cargo build --locked -q --manifest-path rock3-tools/sim/rr3-sim/Cargo.toml

echo "== 构建全链四模块 =="
for m in rr3-act rr3-sense rr3-interact rr3-brain; do
        cargo build --locked -q --manifest-path "rock3-modules/$m/Cargo.toml"
done

echo "== rr3-sim --chain（采集→意图→判向→转向→表情，六真进程 mock 闭环）=="
# 取证后稳态段：缺省 hold 60s，逐拍采 health 判"四模块末拍 running 且心跳峰值
# 不触看门狗"（实时性基线；RR3_SIM_HOLD_MS=0 关闭，其它值按毫秒覆写）。
hold_ms="${RR3_SIM_HOLD_MS:-60000}"
args=(--chain)
if [ "$hold_ms" != "0" ]; then
        args+=(--hold-ms "$hold_ms")
fi
# 产物落点随仓根 target-dir（源码区外）：cargo run 复用同一 target-dir，
# 不写死 `<crate>/target`（写死会因产物不在源码区而误报缺件）。
#
# 稳态数值回传（续轮二十八）：job 日志匿名 403，check-run annotation 是唯一
# 无需凭据的取数通道——把 `稳态摘要：` 那行打成 notice/error 注解，CI 的
# since/峰值/写超时/慢写/落盘峰值从此可匿名读取；本地跑同样输出该行，无副作用。
log="${TMPDIR:-/tmp}/rr3-sim-chain.log"
# 落盘慢写抖动重跑（2026-11-21 实测：共享 runner 单次 ≥50ms 写盘偶发一次，
# 与产品链路无关）。只对这一类失败重跑一拍；其它任何失败立即红，不放宽判据。
rc=0
for attempt in 1 2; do
        rc=0
        cargo run --locked -q --manifest-path rock3-tools/sim/rr3-sim/Cargo.toml -- "${args[@]}" 2>&1 | tee "$log" || rc=$?
        [ "$rc" -eq 0 ] && break
        if [ "$attempt" -eq 1 ] && grep -Eq 'log_sink_slow=[1-9]' "$log"; then
                echo "::warning title=sim-chain::首次稳态失败为落盘慢写抖动（log_sink_slow>0），重跑一拍"
                sleep 2
                continue
        fi
        break
done
summary=$(grep '^稳态摘要：' "$log" | tail -1 || true)
# 启动基线全列（批577）：稳态摘要只带 boot_max；「启动基线：」行含首/末/最大与逐
# 模块全列（rrd 注册日志的 boot_ms），同样打成注解供匿名回读——status 的"运行
# 流畅度基线"CI 行由此归档，不再依赖需鉴权的 job 日志。缺行只告警不判红：该行是
# 观测项（无单次上界），但消失必须显形（观测缺供 ≠ 通过）。
baseline=$(grep '^启动基线：' "$log" | tail -1 || true)
if [ "$rc" -ne 0 ]; then
        reason=$(grep -E '^(rr3-sim|rr3-sim --chain)' "$log" | tail -1 || true)
        echo "::error title=sim-chain::${reason:-退出码 ${rc}（详见日志）}"
        [ -n "$summary" ] && echo "::notice title=sim-chain 稳态（失败拍）::${summary}"
        exit "$rc"
fi
[ -n "$summary" ] && echo "::notice title=sim-chain 稳态::${summary}"
if [ -n "$baseline" ]; then
        echo "::notice title=sim-chain 启动基线::${baseline}"
else
        echo "::warning title=sim-chain 启动基线::成功拍未见「启动基线：」行（观测缺供，不判红）"
fi
# 实时性硬门（2026-11-29 批361；批365 修正 log 判据）：稳态摘要已在，按定稿阈值
# 本地判——判据单点住 rock3-tools/ci/audit/ci_steady.py（--summary 读 stdin，不依赖注解
# 上传时序）。越界即红：since/peak ≤300ms（心跳 200ms 的 1.5×）、冷启动 ≤500ms、
# fd/wr/slow=0；log_max_us 只观测不判（共享 runner 落盘峰值长尾，slow 计数已按
# 50ms 慢写线执法）。
# 关闭稳态段（RR3_SIM_HOLD_MS=0）时无摘要，显式跳过并点名；**其余情况摘要缺失
# 即红**（批487 fail-closed）：sim 该打印「稳态摘要：」却没打印 = 实时性判据的
# 前件缺失——旧实现直接 `if [ -n "$summary" ]` 跳过，摘要一旦因 sim 改动或输出
# 截断而消失，整道实时性门静默变绿（"没测"伪装成"健康"），正是本门最该防的形态。
if [ "$hold_ms" = "0" ]; then
        echo "SKIP  稳态段显式关闭（RR3_SIM_HOLD_MS=0）——实时性门不执行"
elif [ -z "$summary" ]; then
        echo "::error title=sim-chain 实时性::稳态段已开启（hold=${hold_ms}ms）但日志无「稳态摘要：」行——实时性判据前件缺失（fail-closed）"
        exit 1
else
        # 失败注解必须带越界明细：job 日志匿名 403，注解是唯一公开取数面——只写
        # 通用阈值等于把"到底哪项超了、超到多少"留在不可读的日志里。多行会被
        # 拆条并只留前 10 条，故明细压成单行（换行 → 分号）。
        if ! verdict=$(printf '%s\n' "$summary" | python3 "$REPO_ROOT/rock3-tools/ci/audit/ci_steady.py" --summary - 2>&1); then
                echo "::error title=sim-chain 实时性::${verdict//$'\n'/；}"
                exit 1
        fi
        printf '%s\n' "$verdict"
fi
exit 0
