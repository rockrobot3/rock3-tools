#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""流水线结构审计自检（批553 按职责拆分：夹具与负例轮次住
workflows_audit_fixtures.py，本文件只组装断言与打印）；条数以输出为准。"""

import pathlib

import windows_scope
from workflow_release import distro_problems
from workflow_catalog import JOB_STEPS
from workflow_rules import (
    audit,
    chip_problems,
    esp_image_problems,
    paths_ignore_problems,
)
from workflows_audit_fixtures import (
    _chip_leg,
    _gate_cov_bads,
    _image_platform_bads,
    _tag_anon_sched_bads,
    _write_bad,
    _write_flows,
    _write_good,
    _write_limits,
    _write_platforms,
)


def _cases(bad):
    """返回常备断言用例表（其余由各负例夹具在 self_test 内追加）。

    表驱动（批744）：每行 = (名字, 必现子串元组)，断言只写一次。原实现 31 条
    逐条展开的 `any(...)` 把函数 CC 推到 33（Python 面最高），加一条用例就要
    复制一整行表达式；现在表里加一行即可，复合判据就是二元组。
    """
    rows = [
        ("缺 concurrency 被抓", ("concurrency",)),
        ("缺 timeout 被抓", ("timeout-minutes",)),
        ("版本漂移被抓", ("版本漂移",)),
        ("needs 悬空被抓", ("不存在的 job",)),
        ("needs 成环被抓", ("成环",)),
        ("push 无范围被抓", ("branches/tags",)),
        ("工具链未钉版被抓", ("工具链未显式钉",)),
        ("缓存缺 workspaces 被抓", ("缺 workspaces",)),
        ("paths-ignore 缺失被抓", ("paths-ignore",)),
        ("hosts 缺 paths-ignore 被抓", ("hosts.yml", "纯文档应跳过")),
        ("publish 可取消被抓", ("cancel-in-progress: false",)),
        ("job 超限被抓", ("> 上限",)),
        ("continue-on-error 被抓", ("continue-on-error",)),
        ("缺 permissions 被抓", ("缺顶层 permissions",)),
        ("芯片矩阵缩水被抓", ("五芯片覆盖不得缩水",)),
        ("芯片 job 缺失被抓", ("缺 job esp32-gates",)),
        ("芯片验证步骤缺失被抓", ("验证步骤",)),
        ("riscv 镜像腿缺失被抓", ("缺 job riscv-image",)),
        ("发布面缺腿被抓", ("缺发布 job",)),
        ("发布矩阵缺 arm64 被抓", ("build 矩阵缺",)),
        ("发布镜像冒烟缺失被抓", ("stage-image.sh",)),
        ("发布运行面缺模块被抓", ("运行面缺模块 sense",)),
        ("门禁 job 缩水被抓", ("缺 job conventions",)),
        ("固件缺 S3 被抓", ("未构建 S3 目标",)),
        ("发布包腿未托管被抓", ("未推 rockrobot3-distro",)),
        ("发布总账腿缺失被抓", ("未复用 rock3-tools/ci/lib/release-verify.sh",)),
        ("匿名回读 workflow 缺失被抓", ("缺 workflow release-anon.yml",)),
        ("制品面缺齐套巡检被抓", ("未接 release-verify.sh",)),
        ("制品面缺名被抓", ("未推 rockrobot3-buildroot",)),
        ("集成腿缺验证脚本被抓", ("缺验证脚本 distro-smoke.sh",)),
    ]
    cases = [(name, any(all(s in b for s in must) for b in bad))
             for name, must in rows]
    cases.append(("好例零误报", not any("good.yml" in b for b in bad)))
    return cases


def _extra_cases(bads):
    """bad2..bad9 的追加断言（批284–493）：每条负例必须被点名，好例不得误报。

    表驱动（批748）：(见 bads 的键, 名字, 必现子串元组)；反向判据（"不得出现"）
    单列在表尾。原实现 13 条逐条展开的 `any(...)` 是 Python CC 次高点（16）。
    """
    rows = [
        ("tags", "制品标签漏 v 被抓", ("标签必须 v<VER>",)),
        ("anon", "匿名回读丢签名被抓", ("缺 --with-signature",)),
        ("anon", "匿名回读类别被削被抓", ("类别必须 image,firmware",)),
        ("anon", "匿名回读固定 tag 被抓", ("必须 --tag auto",)),
        ("sched", "匿名回读缺周程被抓", ("缺 schedule",)),
        ("gate", "门禁主线入口被削被抓", ("缺判据入口 rock3-tools/ci/check.sh",)),
        ("cov", "覆盖率入口被削被抓",
         ("缺覆盖率入口 cargo llvm-cov --locked --workspace",)),
        ("image", "镜像面 paths 多于 scope 被抓", ("镜像面清单失配", "未覆盖")),
        ("refs", "镜像面 job 引用脚本未列 paths 被抓",
         ("job 引用 rock3-tools/deploy/ota-bundle.sh",)),
        # 镜像面准入 job 未钉反例（批490）：buildroot 夹具只有 release，scope 缺席——
        # scope 是"漏 marker 必红"的唯一执法点，删掉它必须被结构审计点名。
        ("image", "buildroot 缺 scope 被抓", ("缺 job scope",)),
        # 自检步骤被删反例（批491）：bad5 的 scripts 只跑四个主审计，缺 ci-status 等
        # 逐件自检——扩表后必须被点名（删一条 --self-test 步骤 = 判据件无人守）。
        ("gate", "自检步骤被删被抓", ("缺判据入口 rock3-tools/ci/ci-status.sh",)),
        # 镜像面 job 判据入口被换反例（批492）：bad8 的 buildroot 夹具只有 release 且
        # 内跑 ota-bundle，缺 release-tag / oras / release-verify 三个入口。
        ("refs", "镜像面 job 判据入口被削被抓", ("job release 缺判据入口",)),
        # 平台腿判据入口（批493）：只点名被换掉的那条，其余三腿入口正确不误报。
        ("plat", "平台腿判据入口被削被抓",
         ("job autonomy-face 缺验证步骤 rock3-tools/ci/platform/autonomy-face.sh",)),
    ]
    cases = [
        (name, any(all(s in b for s in must) for b in bads[key]))
        for key, name, must in rows
    ]
    cases.append(("平台腿入口正确不误报",
                  not any("job ipct003 缺验证步骤" in b for b in bads["plat"])))
    return cases


def _pin_cases():
    """矩阵腿验证步骤逐针（批539）：完整腿零误报，每一根针删了都必须红。"""
    triples = [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-musl",
        "riscv64gc-unknown-linux-gnu",
    ]
    pins = JOB_STEPS["cross-artifacts"]
    full = _chip_leg(triples + pins)
    cases = [("完整矩阵腿零步骤误报",
               not any("缺验证步骤" in b
                       for b in chip_problems(full, pathlib.Path("platforms.yml"))))]
    for pin in pins:
        errs = chip_problems(full.replace(pin, "REMOVED"), pathlib.Path("platforms.yml"))
        cases.append((f"矩阵腿步骤被删被抓：{pin}",
                      any(f"缺验证步骤 {pin}" in b for b in errs)))
    return cases


def _live_line_cases():
    """注释掉的步骤/路径/出包不算在场（批540/541）：只认活行。"""
    triples = ["x86_64-unknown-linux-gnu"]
    full = _chip_leg(triples + JOB_STEPS["cross-artifacts"])
    pin = "cross-tests.sh"
    commented = full.replace(f"      - run: echo {pin}", f"      # - run: echo {pin}")
    errs = chip_problems(commented, pathlib.Path("platforms.yml"))
    cases = [(f"注释掉的步骤不算在场：{pin}",
              any(f"缺验证步骤 {pin}" in b for b in errs))]
    trig = (
        "on:\n  push:\n"
        "    # paths-ignore: [\"rock3-docs/**\", \"**.md\"]\n"
        "  pull_request:\n    # paths-ignore: [\"rock3-docs/**\", \"**.md\"]\n"
    )
    perr = paths_ignore_problems(trig, pathlib.Path("hosts.yml"))
    cases.append(("注释掉的 paths-ignore 不算跳过面",
                  any("push 触发缺 paths-ignore" in b for b in perr)))
    blk = [
        "    runs-on: ubuntu-latest",
        "    steps:",
        "      # - run: bash rock3-tools/deploy/pack-bundle.sh",
        "      - run: bash rock3-tools/ci/platform/bundle-contract.sh",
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
    return cases


def _esp_image_cases():
    """ESP 工具链消费者的镜像钉版（批574）：好例零误报，漂移/缺失/注释三向判定。"""
    good = (
        "jobs:\n"
        "  esp:\n"
        "    runs-on: ubuntu-24.04\n"
        "    timeout-minutes: 5\n"
        "    steps:\n"
        "      - uses: ./.github/actions/esp-toolchain\n"
        "  plain:\n"
        "    runs-on: ubuntu-latest\n"
        "    timeout-minutes: 5\n"
        "    steps:\n"
        "      - run: echo hi\n"
    )
    drift = good.replace("runs-on: ubuntu-24.04", "runs-on: ubuntu-latest")
    missing = good.replace("    runs-on: ubuntu-24.04\n", "")
    commented = (
        "jobs:\n"
        "  esp:\n"
        "    runs-on: ubuntu-latest\n"
        "    timeout-minutes: 5\n"
        "    steps:\n"
        "      # - uses: ./.github/actions/esp-toolchain\n"
        "      - run: echo hi\n"
    )
    return [
        ("ESP 腿钉版零误报",
         not esp_image_problems(good, pathlib.Path("platforms.yml"))),
        ("ESP 腿镜像漂移被抓",
         any("runs-on: ubuntu-latest" in b
             for b in esp_image_problems(drift, pathlib.Path("x.yml")))),
        ("ESP 腿缺镜像被抓",
         any("缺 runs-on" in b
             for b in esp_image_problems(missing, pathlib.Path("x.yml")))),
        ("注释掉的 ESP 消费不算",
         not esp_image_problems(commented, pathlib.Path("x.yml"))),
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
        bad2, bad3, bad4 = _tag_anon_sched_bads(root, wf)
        bad5, bad6 = _gate_cov_bads(root, wf)
        bad7, bad8, bad9 = _image_platform_bads(root, wf)
        bads = {
            "tags": bad2,
            "anon": bad3,
            "sched": bad4,
            "gate": bad5,
            "cov": bad6,
            "image": bad7,
            "refs": bad8,
            "plat": bad9,
        }

    cases = _cases(bad)
    cases += _extra_cases(bads)
    cases += _pin_cases()
    cases += _live_line_cases()
    cases += _esp_image_cases()
    cases += windows_scope.selftest_cases()
    for name, ok in cases:
        print(("PASS  " if ok else "FAIL  ") + name)
    return 0 if all(ok for _, ok in cases) else 1
