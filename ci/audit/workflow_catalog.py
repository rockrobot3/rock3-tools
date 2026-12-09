# SPDX-License-Identifier: Apache-2.0
"""流水线结构判据的锚定数据（2026-12-02 批582 自 workflow_rules 下沉）。

这些表是"哪条腿、哪个 job、哪条步骤必须存在"的契约数据：改表 = 结构性评审，
规则核（workflow_rules.py）只消费、不自带第二份。消费方：workflow_rules（结构
判据）、workflows_audit_selftest（自检钉数）、workflows_audit_fixtures（上限夹具）。
真源叙述见 rock3-docs/process/ci-workflows.md。
"""

# action 引用矩阵（升级 = 显式提交改本表；值 = 允许的完整引用）
ACTION_MATRIX = {
    "actions/checkout": {"v7"},
    "actions/upload-artifact": {"v7"},
    "actions/download-artifact": {"v8"},
    "actions/cache": {"v5"},
    "Swatinem/rust-cache": {"v2"},
    "dtolnay/rust-toolchain": {"stable"},
    "docker/setup-qemu-action": {"v4"},
    "docker/setup-buildx-action": {"v4"},
    "docker/login-action": {"v4"},
    "taiki-e/install-action": {"v2"},
    "softprops/action-gh-release": {"v3"},
    "oras-project/setup-oras": {"v2"},
    "sigstore/cosign-installer": {"v3"},
}

# 工具链基线与作业上限（结构真源 = rock3-docs/process/ci-workflows.md；升级走显式提交）
TOOLCHAIN = "1.100.0"
MAX_JOBS = 10
# ESP 工具链消费者的镜像钉版（批574）：esp-toolchain 装 espup + ESP-IDF v5.2.2，
# Python 依赖面固定在 ≤3.12；ubuntu-latest 已漂到 3.14，漂移会让构建红在
# esp-idf-sys build script（归因跨三层）。任何引用该 action 的 job 必须显式钉
# ESP_IMAGE——2026-12-02 的复盘中 platforms 三条腿钉了、integration.matrix 漏了。
ESP_ACTION = "./.github/actions/esp-toolchain"
ESP_IMAGE = "ubuntu-24.04"
# 跨多清单共写仓根 target-dir 的作业：rust-cache 必须全量缓存共享依赖
CACHE_ALL_JOBS = {"conventions", "sim-assemble", "sim-chain", "matrix", "install-smoke", "arm64-deb"}

# 五芯片验证面（platforms.yml）：每条矩阵腿都是独立开发板环境的回执，
# 删除/改名任何一条即"某芯片不再被流水线验证"——用显式清单钉住。
CHIP_MATRIX = {
    "cross-artifacts": [
        "x86_64-unknown-linux-gnu",       # 英特尔 / AMD
        "aarch64-unknown-linux-musl",     # 瑞芯微 RK3566/RK3588
        "riscv64gc-unknown-linux-gnu",    # 进迭时空 SpacemiT K1/K3
    ],
    "esp32-gates": ["chip: esp32", "chip: esp32s3"],
    # RISC-V 发布镜像构建门：腿与脚本都钉住，删掉即"镜像路径不再被验证"。
    "riscv-image": ["build-riscv-image.sh"],
}

# 矩阵腿的验证步骤（脚本名即判据锚）：腿在而步骤被删，等于覆盖名存实亡。
# 集成腿的验证脚本（批289）：job 名在场不等于腿活着——step 被换成 echo 时，
# 名与超时全都还在，流水线照样绿。与 JOB_STEPS 同型，只是载体是 integration.yml。
INTEGRATION_STEPS = {
    "distro-smoke": ["distro-smoke.sh"],
    "install-smoke": ["install-smoke.sh"],
    "ota-sign": ["ota-sign-smoke.sh"],
    "rk3566-onboard": ["rk3566-onboard-check.sh"],
    "buildroot-assembly": ["buildroot-assembly-smoke.sh"],
    "sim-assemble": ["sim-assemble.sh"],
    "sim-chain": ["sim-chain.sh"],
}
# 门禁主线各 job 的判据入口（批291）：conventions 若不再跑 check.sh、scripts 若不再
# 跑三个审计，job 名与超时全在而门禁整体静默——这是比单腿失效更彻底的空转形态。
GATE_STEPS = {
    "conventions": ["rock3-tools/ci/check.sh"],
    "release": ["cargo test --locked --release --workspace"],
    "supply": ["rock3-tools/ci/platform/supply-audit.sh --strict"],
    "alsa": ["-p rr-hal --features alsa"],
    "ota-bundle": ["rock3-tools/deploy/ota-bundle.sh"],
    "scripts": [
        # 逐件自检入口（批491 补全）：原先只钉四个主审计，其余自检被删后 job 依旧
        # 绿——删一条 `--self-test` 步骤 = 该判据件从此无人守，与本清单目的相反。
        # 新增判据自检须同批登记（README 台账同纪律）。
        "rock3-tools/ci/audit/workflows_audit.py",
        "rock3-tools/ci/audit/metrics.py",
        "rock3-tools/ci/audit/release_sets.py",
        "rock3-tools/ci/audit/gate_steps_audit.py",
        "rock3-tools/ci/audit/unsafe_audit.py",
        "rock3-tools/ci/audit/baselines_audit.py",
        "rock3-tools/ci/audit/commit_msg_audit.py",
        "rock3-tools/ci/audit/path_scan.py",
        "rock3-tools/ci/audit/lockio_audit.py",
        "rock3-tools/ci/audit/cargo_deps.py",
        "rock3-tools/ci/lib/skip.sh",
        "rock3-tools/ci/lib/release-tag.sh",
        "rock3-tools/ci/lib/release-verify.sh",
        "rock3-tools/ci/lib/log-digest.sh",
        "rock3-tools/ci/ci-status.sh",
        "rock3-tools/ci/platform/docs_gate_selftest.sh",
        "rock3-tools/ci/platform/bundle-contract.sh",
        "rock3-tools/ci/platform/manifest-platforms.py",
        "rock3-base/os/buildroot/board/radxa-zero3/rrd-supervise.sh",
    ],
}
# 覆盖率观测面（批293）：两个 job 的产物靠 upload-artifact 落地，而该 action 默认
# if-no-files-found=warn——把 llvm-cov 那步换成 echo，job 依旧绿、覆盖率数据静默消失。
COVERAGE_STEPS = {
    "workspace": ["cargo llvm-cov --locked --workspace"],
    "independent": ["cargo llvm-cov --locked --manifest-path"],
}
JOB_STEPS = {
    "cross-artifacts": [
        # 构建与 golden：腿的最小存在面。
        "cross-artifacts.sh",
        "ipct003_dump",
        # 目标 ISA 单测（批538）：矩阵腿里唯一"真跑测试"的步骤（native 腿不参与）。
        # 此前只钉构建与 golden 对拍——删掉它或把条件改成 native-only，腿名仍在、
        # 流水线仍绿，而"交叉腿跑过单测"没有任何回执。条件一并与脚本同钉。
        "cross-tests.sh",
        "matrix.mode != 'native'",
        # 其余五条判据步骤（批539）：golden 逐字节对拍 / aarch64 包契约 / 装机器
        # 负例 / 目标 ISA 执行冒烟 / 七件产物上传。这些步骤此前只活在 workflow 文本
        # 里，删掉任一条 run 仍绿而对应证据消失；逐条入锚，删一即点名。
        "rock3-contracts/wire/golden/event-header-128.hex",
        "bundle-contract.sh",
        "install-bundle.sh",
        "用法: rrd",
        "name: artifacts-${{ matrix.triple }}",
    ],
    "arm64-deb": ["arm64-deb-check.sh"],
    "esp32-gates": [
        "periph-base-check.sh",
        # classic 的三门已随批728 迁到 esp32-classic-aux；本腿只剩 S3 档的
        # act-sense（脚本参数为 matrix.chip=esp32s3）。
        "rr3-act-sense-espidf-check.sh",
    ],
    # classic 辅助腿（批511 拆出 uart-echo，批728 再平衡）：uart-echo + espidf-std /
    # 哨兵 / act-sense(classic)。入口按 job 名钉住，删/换即红。
    "esp32-classic-aux": [
        "esp-uart-echo-check.sh",
        "espidf-std-check.sh",
        "espidf-sentinel-check.sh",
        "rr3-act-sense-espidf-check.sh",
    ],
    # 宿主等价面与自治/对拍腿（批493 补钉）：这四腿此前只有 job 名在场，判据命令
    # 换成 `echo` 不会红——宿主测试与跨架构对拍是本仓"非 Linux 平台也真跑"的
    # 唯一回执，入口不可静默消失。
    "host-macos": ["cargo test --locked --workspace", "cargo test --locked -q --manifest-path"],
    # Windows L1：workspace 编译/测试 + 独立工程"中性子集"。四条路径逐条入锚
    # （批736）：数组是手维护的，此前删一行/清空数组都不用红——审计只钉住
    # workspace 那一步，Windows 独立面会静默缩水。排除面（rock3-modules/ota/esp/UDS
    # 工具）是已知覆盖缺口，改子集须同批评审。
    "host-windows": [
        "cargo check --locked --workspace",
        "rock3-tools/cli/rr3-mkmod",
        "rock3-tools/libs/periph-mech",
        "rock3-tools/cli/rr3-codegen",
        "rock3-tools/cli/rr3-pack",
        "rock3-tools/cli/rr3-ctl",
    ],
    "autonomy-face": ["rock3-tools/ci/platform/autonomy-face.sh"],
    "ipct003": ["rock3-tools/ci/platform/ipct003.sh --strict"],
}


