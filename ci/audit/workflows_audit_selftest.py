#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""流水线结构审计自检夹具（与规则核分离，保持单文件 <500 行）；断言条数以输出为准。"""

import pathlib

from workflow_release import distro_problems
from workflow_rules import JOB_STEPS, MAX_JOBS, audit, chip_problems, paths_ignore_problems


def _write_good(wf):
    """写入 good.yml 零误报夹具。"""
    (wf / "good.yml").write_text(
        "name: good\non:\n  push:\n    branches: [main]\n"
        "permissions:\n  contents: read\n"
        "concurrency:\n  group: g\njobs:\n"
        "  a:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - uses: actions/checkout@v7\n"
        "      - uses: dtolnay/rust-toolchain@stable\n"
        '        with:\n          toolchain: "1.100.0"\n'
        "      - uses: Swatinem/rust-cache@v2\n"
        "        with:\n          workspaces: base/runtime\n",
        encoding="utf-8",
    )


def _write_bad(wf):
    """写入 bad.yml 常规违规夹具。"""
    (wf / "bad.yml").write_text(
        "name: bad\non:\n  push:\njobs:\n  b:\n    runs-on: ubuntu-latest\n"
        "    needs: [nope]\n"
        "    steps:\n      - uses: actions/checkout@v5\n"
        "      - uses: dtolnay/rust-toolchain@stable\n"
        "      - uses: Swatinem/rust-cache@v2\n"
        "      - run: echo hi\n        continue-on-error: true\n",
        encoding="utf-8",
    )


def _write_flows(wf):
    """写入 noperm/integration/publish 流程夹具。"""
    (wf / "noperm.yml").write_text(
        "name: noperm\non:\n  push:\n    branches: [main]\n"
        "concurrency:\n  group: n\njobs:\n"
        "  a:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - uses: actions/checkout@v7\n",
        encoding="utf-8",
    )
    (wf / "integration.yml").write_text(
        "name: integ\non:\n  push:\n    branches: [main]\n  pull_request:\n"
        "concurrency:\n  group: i\njobs:\n"
        "  a:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - uses: actions/checkout@v7\n"
        # 集成腿负例（批289）：distro-smoke 换成 echo，其余腿保留脚本——只有它该被点名。
        "  distro-smoke:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: echo no-op\n"
        "  install-smoke:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/ci/platform/install-smoke.sh\n"
        "  ota-sign:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/ci/platform/ota-sign-smoke.sh\n"
        "  rk3566-onboard:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/ci/platform/rk3566-onboard-check.sh\n"
        "  buildroot-assembly:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/ci/platform/buildroot-assembly-smoke.sh\n"
        "  sim-assemble:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/ci/platform/sim-assemble.sh\n"
        "  sim-chain:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/ci/platform/sim-chain.sh\n",
        encoding="utf-8",
    )
    (wf / "publish.yml").write_text(
        "name: pub\non:\n  push:\n    tags: [\"v*\"]\n"
        "concurrency:\n  group: p\n  cancel-in-progress: true\njobs:\n"
        "  a:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - uses: actions/checkout@v7\n"
        "  build:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    strategy:\n      matrix:\n        include:\n"
        "          - arch: amd64\n            platform: linux/amd64\n"
        "    steps:\n      - uses: actions/checkout@v7\n"
        "      - run: |\n"
        "          cargo build -q --locked --release -p rrd\n"
        "          for m in act brain connect interact power; do\n"
        '            cargo build -q --locked --release --manifest-path "modules/rr3-$m/Cargo.toml"\n'
        "          done\n"
        "          cargo build -q --locked --release --manifest-path tools/rrctl/Cargo.toml\n"
        "          cargo build -q --locked --release --manifest-path base/ota/rr3-ota-ctl/Cargo.toml\n"
        "          cargo build -q --locked --release --manifest-path tools/rr3-pack/Cargo.toml\n"
        "  firmware:\n    if: startsWith(github.ref, 'refs/tags/v')\n"
        "    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: echo classic\n"
        # distro 腿故意只留出包一步（缺契约断言/双载体托管/sha256）：新判据要有靶子。
        "  distro-bundle:\n    if: startsWith(github.ref, 'refs/tags/v')\n"
        "    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: bash tools/deploy/pack-bundle.sh\n"
        # 总账腿同样只留空壳（不接 release-verify.sh、不声明三类）：判据要有靶子。
        "  release-verify:\n    if: startsWith(github.ref, 'refs/tags/v')\n"
        "    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: echo no-op\n",
        encoding="utf-8",
    )


def _chip_leg(needles):
    """造一条含全部针的矩阵腿文本（chip_problems 只认 platforms.yml 的文本面）。"""
    steps = "".join(f"      - run: echo {n}\n" for n in needles)
    return (
        "jobs:\n  cross-artifacts:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n" + steps
    )


def _write_limits(wf):
    """写入 big/cycle 规模与成环夹具。"""
    many = "".join(
        f"  j{i}:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        for i in range(MAX_JOBS + 1)
    )
    (wf / "big.yml").write_text(
        "name: big\non:\n  push:\n    branches: [main]\n"
        "concurrency:\n  group: b\njobs:\n" + many,
        encoding="utf-8",
    )
    (wf / "cycle.yml").write_text(
        "name: cyc\non:\n  push:\n    branches: [main]\n"
        "concurrency:\n  group: c\njobs:\n"
        "  a:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n    needs: [b]\n"
        "  b:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n    needs: [a]\n",
        encoding="utf-8",
    )


def _write_platforms(wf, root):
    """写入 platforms/gate/buildroot 平台与门禁夹具（含镜像面 scope 脚本同源件）。"""
    (wf / "platforms.yml").write_text(
        "name: platforms\non:\n  push:\n    branches: [main]\n"
        "permissions:\n  contents: read\n"
        "concurrency:\n  group: p\njobs:\n"
        "  cross-artifacts:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: echo x86_64-unknown-linux-gnu\n",
        encoding="utf-8",
    )
    # hosts 夹具（批524）：**故意不带 paths-ignore**——纯文档跳过面必须被点名。
    # 批518 把它从 platforms 拆出时只搬了 job，没搬这条约束，删掉也不会有判据报警。
    (wf / "hosts.yml").write_text(
        "name: hosts\non:\n  push:\n    branches: [main]\n"
        "permissions:\n  contents: read\n"
        "concurrency:\n  group: h\njobs:\n"
        "  host-windows:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - run: echo ok\n",
        encoding="utf-8",
    )
    (wf / "gate.yml").write_text(
        "name: g\non:\n  push:\n    branches: [main]\n"
        "permissions:\n  contents: read\n"
        "concurrency:\n  group: g\njobs:\n"
        "  lint:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    steps:\n      - uses: actions/checkout@v7\n",
        encoding="utf-8",
    )
    # 镜像面两份清单同源夹具（批480）：paths 两项与 scope 正则两项逐项对齐，
    # 缺任一侧的负例在 self_test 里另加。
    br_paths = (
        "    paths:\n"
        '      - "base/os/buildroot/**"\n'
        '      - ".github/workflows/buildroot.yml"\n'
    )
    (wf / "buildroot.yml").write_text(
        "name: br\non:\n  push:\n    tags: [\"v*\"]\n" + br_paths +
        "permissions:\n  contents: read\n"
        "concurrency:\n  group: br\njobs:\n"
        "  release:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
        "    if: startsWith(github.ref, 'refs/tags/v')\n"
        "    permissions:\n      contents: read\n      packages: write\n"
        "    steps:\n      - run: oras push ghcr.io/o/rockrobot3-ota:v${VER}\n",
        encoding="utf-8",
    )
    platform = root / "tools" / "ci" / "platform"
    platform.mkdir(parents=True)
    (platform / "buildroot-scope.sh").write_text(
        "#!/usr/bin/env bash\nrr3_scope_hit() {\n"
        "  printf '%s\\n' \"$1\" | grep -qE "
        "'^(base/os/buildroot/|\\.github/workflows/buildroot\\.yml$)'\n}\n",
        encoding="utf-8",
    )


def _cases(bad):
    """返回 31 条常备断言用例表（另有 14 条由各负例夹具在 self_test 内追加）。"""
    return [
        ("缺 concurrency 被抓", any("concurrency" in b for b in bad)),
        ("缺 timeout 被抓", any("timeout-minutes" in b for b in bad)),
        ("版本漂移被抓", any("版本漂移" in b for b in bad)),
        ("needs 悬空被抓", any("不存在的 job" in b for b in bad)),
        ("needs 成环被抓", any("成环" in b for b in bad)),
        ("push 无范围被抓", any("branches/tags" in b for b in bad)),
        ("工具链未钉版被抓", any("工具链未显式钉" in b for b in bad)),
        ("缓存缺 workspaces 被抓", any("缺 workspaces" in b for b in bad)),
        ("paths-ignore 缺失被抓", any("paths-ignore" in b for b in bad)),
        ("hosts 缺 paths-ignore 被抓",
         any("hosts.yml" in b and "纯文档应跳过" in b for b in bad)),
        ("publish 可取消被抓", any("cancel-in-progress: false" in b for b in bad)),
        ("job 超限被抓", any("> 上限" in b for b in bad)),
        ("continue-on-error 被抓", any("continue-on-error" in b for b in bad)),
        ("缺 permissions 被抓", any("缺顶层 permissions" in b for b in bad)),
        ("芯片矩阵缩水被抓", any("五芯片覆盖不得缩水" in b for b in bad)),
        ("芯片 job 缺失被抓", any("缺 job esp32-gates" in b for b in bad)),
        ("芯片验证步骤缺失被抓", any("验证步骤" in b for b in bad)),
        ("riscv 镜像腿缺失被抓", any("缺 job riscv-image" in b for b in bad)),
        ("发布面缺腿被抓", any("缺发布 job" in b for b in bad)),
        ("发布矩阵缺 arm64 被抓", any("build 矩阵缺" in b for b in bad)),
        ("发布镜像冒烟缺失被抓", any("stage-image.sh" in b for b in bad)),
        ("发布运行面缺模块被抓", any("运行面缺模块 sense" in b for b in bad)),
        ("门禁 job 缩水被抓", any("缺 job conventions" in b for b in bad)),
        ("固件缺 S3 被抓", any("未构建 S3 目标" in b for b in bad)),
        ("发布包腿未托管被抓", any("未推 rockrobot3-distro" in b for b in bad)),
        ("发布总账腿缺失被抓", any("未复用 tools/ci/lib/release-verify.sh" in b for b in bad)),
        ("匿名回读 workflow 缺失被抓", any("缺 workflow release-anon.yml" in b for b in bad)),
        ("制品面缺齐套巡检被抓", any("未接 release-verify.sh" in b for b in bad)),
        ("制品面缺名被抓", any("未推 rockrobot3-buildroot" in b for b in bad)),
        ("集成腿缺验证脚本被抓", any("缺验证脚本 distro-smoke.sh" in b for b in bad)),
        ("好例零误报", not any("good.yml" in b for b in bad)),
    ]


def self_test():
    """建临时夹具跑 audit 并逐条打印断言结果（条数以输出为准）。"""
    import tempfile

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        wf = root / ".github" / "workflows"
        wf.mkdir(parents=True)
        _write_good(wf)
        _write_bad(wf)
        _write_flows(wf)
        _write_limits(wf)
        _write_platforms(wf, root)
        bad = audit(root)
        # 标签口径负例（批284）：同一 job 把 v<VER> 改回 <VER>，必须被当场点名。
        (wf / "buildroot.yml").write_text(
            "name: br\non:\n  push:\n    tags: [\"v*\"]\n"
            "    paths:\n"
            '      - "base/os/buildroot/**"\n'
            '      - ".github/workflows/buildroot.yml"\n'
            "permissions:\n  contents: read\n"
            "concurrency:\n  group: br\njobs:\n"
            "  release:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    if: startsWith(github.ref, 'refs/tags/v')\n"
            "    permissions:\n      contents: read\n      packages: write\n"
            "    steps:\n      - run: oras push ghcr.io/o/rockrobot3-ota:${VER}\n",
            encoding="utf-8",
        )
        bad2 = audit(root)
        # 匿名回读命令负例（批286）：丢签名、砍类别、固定 tag——三者都必须被点名。
        (wf / "release-anon.yml").write_text(
            "name: release-anon\non:\n  schedule:\n    - cron: \"0 3 * * 1\"\n"
            "permissions:\n  contents: read\nconcurrency:\n  group: a\n"
            "  cancel-in-progress: true\njobs:\n"
            "  anon:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: bash tools/ci/lib/release-verify.sh --tag v0.0.8 --classes image\n",
            encoding="utf-8",
        )
        bad3 = audit(root)
        # 周程触发负例（批287）：删 schedule 只剩手动，必须点名（runs 永远 0 的隐蔽失效）。
        (wf / "release-anon.yml").write_text(
            "name: release-anon\non:\n  workflow_dispatch:\n"
            "permissions:\n  contents: read\nconcurrency:\n  group: a\n"
            "  cancel-in-progress: true\njobs:\n"
            "  anon:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: bash tools/ci/lib/release-verify.sh --tag auto "
            "--with-signature --classes image,firmware\n",
            encoding="utf-8",
        )
        bad4 = audit(root)
        # 门禁主线入口负例（批291）：conventions 换成 echo，其余 job 保留判据入口。
        (wf / "gate.yml").write_text(
            "name: g\non:\n  push:\n    branches: [main]\n"
            "permissions:\n  contents: read\nconcurrency:\n  group: g\njobs:\n"
            "  conventions:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: echo no-op\n"
            "  release:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: cargo test --locked --release --workspace\n"
            "  supply:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: bash tools/ci/platform/supply-audit.sh --strict\n"
            "  alsa:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: cargo check -p rr-hal --features alsa\n"
            "  ota-bundle:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: bash tools/deploy/ota-bundle.sh\n"
            "  scripts:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: |\n"
            "          python3 tools/ci/audit/workflows_audit.py\n"
            "          python3 tools/ci/audit/metrics.py\n"
            "          python3 tools/ci/audit/release_sets.py\n"
            "          python3 tools/ci/audit/gate_steps_audit.py\n",
            encoding="utf-8",
        )
        bad5 = audit(root)
        # 覆盖率入口负例（批293）：workspace 换成 echo，independent 保留——只该点名前者。
        (wf / "coverage.yml").write_text(
            "name: coverage\non:\n  push:\n    branches: [main]\n"
            "permissions:\n  contents: read\nconcurrency:\n  group: cov\njobs:\n"
            "  workspace:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: echo no-op\n"
            "  independent:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: cargo llvm-cov --locked --manifest-path tools/x/Cargo.toml\n",
            encoding="utf-8",
        )
        bad6 = audit(root)
        # 镜像面清单失配负例（批480）：scope 正则只剩 workflow 文件一项，paths 仍两项
        # ——必须点名"paths 有而 scope 未覆盖"（该路径改动将不触发镜像面判定）。
        (root / "tools" / "ci" / "platform" / "buildroot-scope.sh").write_text(
            "#!/usr/bin/env bash\nrr3_scope_hit() {\n"
            "  printf '%s\\n' \"$1\" | grep -qE "
            "'^(\\.github/workflows/buildroot\\.yml$)'\n}\n",
            encoding="utf-8",
        )
        bad7 = audit(root)
        # 镜像面引用面负例（批481）：paths/scope 已同集，但 job 引用了
        # tools/deploy/ota-bundle.sh 而 paths 未列——脚本改了不触发镜像。
        (wf / "buildroot.yml").write_text(
            "name: br\non:\n  push:\n    tags: [\"v*\"]\n"
            "    paths:\n"
            '      - "base/os/buildroot/**"\n'
            "permissions:\n  contents: read\n"
            "concurrency:\n  group: br\njobs:\n"
            "  release:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    if: startsWith(github.ref, 'refs/tags/v')\n"
            "    permissions:\n      contents: read\n      packages: write\n"
            "    steps:\n      - run: bash tools/deploy/ota-bundle.sh\n",
            encoding="utf-8",
        )
        (root / "tools" / "ci" / "platform" / "buildroot-scope.sh").write_text(
            "#!/usr/bin/env bash\nrr3_scope_hit() {\n"
            "  printf '%s\\n' \"$1\" | grep -qE '^(base/os/buildroot/)'\n}\n",
            encoding="utf-8",
        )
        bad8 = audit(root)
        # 平台腿判据入口被换反例（批493）：autonomy-face 换成 echo，其余三腿入口
        # 正确——只该点名它（宿主/自治/对拍腿此前只有 job 名在场）。
        (wf / "platforms.yml").write_text(
            "name: platforms\non:\n  push:\n    branches: [main]\n"
            "permissions:\n  contents: read\n"
            "concurrency:\n  group: p\njobs:\n"
            "  host-macos:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: cargo test --locked --workspace\n"
            "      - run: cargo test --locked -q --manifest-path tools/sim/Cargo.toml\n"
            "  host-windows:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: cargo check --locked --workspace\n"
            "  autonomy-face:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: echo no-op\n"
            "  ipct003:\n    runs-on: ubuntu-latest\n    timeout-minutes: 5\n"
            "    steps:\n      - run: bash tools/ci/platform/ipct003.sh --strict\n",
            encoding="utf-8",
        )
        bad9 = audit(root)

    cases = _cases(bad)
    cases.append(("制品标签漏 v 被抓", any("标签必须 v<VER>" in b for b in bad2)))
    cases.append(("匿名回读丢签名被抓", any("缺 --with-signature" in b for b in bad3)))
    cases.append(("匿名回读类别被削被抓", any("类别必须 image,firmware" in b for b in bad3)))
    cases.append(("匿名回读固定 tag 被抓", any("必须 --tag auto" in b for b in bad3)))
    cases.append(("匿名回读缺周程被抓", any("缺 schedule" in b for b in bad4)))
    cases.append(("门禁主线入口被削被抓", any("缺判据入口 tools/ci/check.sh" in b for b in bad5)))
    cases.append(("覆盖率入口被削被抓", any("缺覆盖率入口 cargo llvm-cov --locked --workspace" in b for b in bad6)))
    cases.append(("镜像面 paths 多于 scope 被抓", any("镜像面清单失配" in b and "未覆盖" in b for b in bad7)))
    cases.append(("镜像面 job 引用脚本未列 paths 被抓",
                  any("job 引用 tools/deploy/ota-bundle.sh" in b for b in bad8)))
    # 镜像面准入 job 未钉反例（批490）：buildroot 夹具只有 release，scope 缺席——
    # scope 是"漏 marker 必红"的唯一执法点，删掉它必须被结构审计点名。
    cases.append(("buildroot 缺 scope 被抓", any("缺 job scope" in b for b in bad)))
    # 自检步骤被删反例（批491）：bad5 的 scripts 只跑四个主审计，缺 ci-status 等
    # 逐件自检——扩表后必须被点名（删一条 --self-test 步骤 = 判据件无人守）。
    cases.append(("自检步骤被删被抓", any("缺判据入口 tools/ci/ci-status.sh" in b for b in bad5)))
    # 镜像面 job 判据入口被换反例（批492）：bad8 的 buildroot 夹具只有 release 且
    # 内跑 ota-bundle，缺 release-tag / oras / release-verify 三个入口。
    cases.append(("镜像面 job 判据入口被削被抓",
                  any("job release 缺判据入口" in b for b in bad8)))
    # 平台腿判据入口（批493）：只点名被换掉的那条，其余三腿入口正确不误报。
    cases.append(("平台腿判据入口被削被抓",
                  any("job autonomy-face 缺验证步骤 tools/ci/platform/autonomy-face.sh" in b
                      for b in bad9)))
    cases.append(("平台腿入口正确不误报",
                  not any("job ipct003 缺验证步骤" in b for b in bad9)))
    # 矩阵腿验证步骤逐针（批539）：JOB_STEPS["cross-artifacts"] 的每一根针都必须
    # "删了会红"。完整腿文本 + 逐针移除，直接调真判据 chip_problems（只认
    # platforms.yml）；针表 import 自 workflow_rules，扩表自动纳入本测。
    triples = [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-musl",
        "riscv64gc-unknown-linux-gnu",
    ]
    pins = JOB_STEPS["cross-artifacts"]
    full = _chip_leg(triples + pins)
    cases.append(("完整矩阵腿零步骤误报",
                  not any("缺验证步骤" in b
                          for b in chip_problems(full, pathlib.Path("platforms.yml")))))
    for pin in pins:
        errs = chip_problems(full.replace(pin, "REMOVED"), pathlib.Path("platforms.yml"))
        cases.append((f"矩阵腿步骤被删被抓：{pin}",
                      any(f"缺验证步骤 {pin}" in b for b in errs)))
    # 注释掉的步骤不算在场（批540）：旧实现按子串判，`# - run: … cross-tests.sh`
    # 仍在文本里就会 PASS——"步骤已死、审计仍绿"。
    pin = "cross-tests.sh"
    commented = full.replace(f"      - run: echo {pin}", f"      # - run: echo {pin}")
    errs = chip_problems(commented, pathlib.Path("platforms.yml"))
    cases.append((f"注释掉的步骤不算在场：{pin}",
                  any(f"缺验证步骤 {pin}" in b for b in errs)))
    # 注释掉的 paths-ignore 同理：跳过面审计也必须只认活行。
    trig = (
        "on:\n  push:\n"
        "    # paths-ignore: [\"docs/**\", \"**.md\"]\n"
        "  pull_request:\n    # paths-ignore: [\"docs/**\", \"**.md\"]\n"
    )
    perr = paths_ignore_problems(trig, pathlib.Path("hosts.yml"))
    cases.append(("注释掉的 paths-ignore 不算跳过面",
                  any("push 触发缺 paths-ignore" in b for b in perr)))
    # 发布面同一口径（批541）：注释掉的出包步骤不算在场，活行口径已下沉到
    # workflow_common.live_needle，结构面与发布面共用。
    blk = [
        "    runs-on: ubuntu-latest",
        "    steps:",
        "      # - run: bash tools/deploy/pack-bundle.sh",
        "      - run: bash tools/ci/platform/bundle-contract.sh",
        "      - run: oras push ghcr.io/o/rockrobot3-distro:v${VER}",
        "      - run: echo rockrobot3-distro distro-sha256.txt",
        "    permissions:",
        "      packages: write",
        "      contents: write",
        "    if: startsWith(github.ref, 'refs/tags/v')",
    ]
    derr = distro_problems(blk, pathlib.Path("publish.yml"))
    cases.append(("注释掉的发布步骤不算在场",
                  any("pack-bundle.sh" in b for b in derr)))
    for name, ok in cases:
        print(("PASS  " if ok else "FAIL  ") + name)
    return 0 if all(ok for _, ok in cases) else 1
