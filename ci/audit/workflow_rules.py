# SPDX-License-Identifier: Apache-2.0
"""GitHub 流水线结构审计规则核：并发组 / job 超时 / action 版本矩阵 / 权限与失败显形 /
五芯片覆盖。

判据（文本扫描，不做 YAML 解析——workflow 由本仓独占维护，形状稳定）：
- 每个 workflow 必须有顶层 `concurrency:`（同 ref 重复跑互相踩是历史事故源）；
- 每个 job 必须有 `timeout-minutes:`（挂死不能烧满 6 小时默认额度）；
- `uses:` 的第三方 action 必须落在 ACTION_MATRIX 登记的引用上——版本升级
  走显式提交改本表，与 rust-toolchain 钉版同一纪律；本地 action（`./`）不查。
- 每个 workflow 必须有顶层 `permissions:`（最小权限显式化）：含
  `contents: read`，不得 `write-all`；job 级额外授权另写，不在本门范围。
- 任何 `continue-on-error` 非 false 即红：失败必须显形，不能把红掩成绿
  （漂红巡检与门禁都靠退出码，掩码等于把治理面掏空）。
- platforms.yml 的五芯片矩阵腿（英特尔/AMD x86_64、瑞芯微 aarch64、进迭时空
  riscv64、esp32、esp32s3）缺任一即红，腿内验证脚本缺一即红；riscv-image
  构建门（腿 + 脚本）同样钉住：覆盖缩水不能只靠评审记得。
- publish.yml 的发布面完整性（五腿 / merge 三架构 / 固件与 distro 资产集）与 buildroot.yml
  的正式制品托管面，判据在 [`workflow_release.py`](workflow_release.py)——只在
  tag 暴露，独立成篇。
- ESP 工具链消费者（`uses: ./.github/actions/esp-toolchain`）必须显式钉
  `runs-on: ubuntu-24.04`：IDF v5.2.2 的 Python 依赖面固定在 ≤3.12，ubuntu-latest
  已漂到 3.14（2026-12-02 真红，先漏了 integration.matrix，靠护栏才抓到）。

入口：`workflows_audit.py`（CLI）与 `workflows_audit_selftest.py`（自检）。
锚定数据（action 矩阵 / 芯片矩阵 / 各 job 判据入口）住 `workflow_catalog.py`，
本文件只留判据逻辑（批582 下沉，恢复单文件行数余量）。
"""

import re

import image_scope
import windows_scope
from workflow_common import has_key, jobs_of, live_needle, step_block, top_block, trigger_block
from workflow_graph import graph_problems
from workflow_release import (
    REQUIRED_JOBS,
    anon_problems,
    buildroot_steps_problems,
    release_artifacts_problems,
    release_problems,
)

from workflow_catalog import (
    ACTION_MATRIX,
    CACHE_ALL_JOBS,
    CHIP_MATRIX,
    COVERAGE_STEPS,
    ESP_ACTION,
    ESP_IMAGE,
    GATE_STEPS,
    INTEGRATION_STEPS,
    JOB_STEPS,
    MAX_JOBS,
    TOOLCHAIN,
)

USES = re.compile(r"^\s*-?\s*uses:\s*(\S+)")
STEP_USES = re.compile(r"^\s*-\s*uses:\s*(\S+)")

def step_problems(rel, jobs):
    """工具链钉版与缓存参数：缺参即红（新结构政策）。"""
    bad = []
    for name, block in jobs:
        for i, line in enumerate(block):
            m = STEP_USES.match(line)
            if not m:
                continue
            ref = m.group(1)
            if ref.startswith("dtolnay/rust-toolchain") and not has_key(
                step_block(block, i), "toolchain", TOOLCHAIN
            ):
                bad.append(f"{rel} job {name} 工具链未显式钉 {TOOLCHAIN}（with.toolchain 缺失或漂移）")
            if ref.startswith("Swatinem/rust-cache"):
                sb = step_block(block, i)
                if not has_key(sb, "workspaces"):
                    bad.append(f"{rel} job {name} rust-cache 缺 workspaces（扫仓库根=空转）")
                if name in CACHE_ALL_JOBS and not has_key(sb, "cache-all-crates", "true"):
                    bad.append(f"{rel} job {name} 跨清单构建缺 cache-all-crates: \"true\"")
    return bad


def esp_image_problems(text, rel):
    """ESP 工具链消费者必须钉受支持镜像（批574）。

    只认活行（注释掉的 `uses` 不算消费）；缺 runs-on 或值不是 ESP_IMAGE 都红
    （fail-closed）：`${{ matrix.os }}` 之类间接写法无法在文本扫描里证明落在受
    支持镜像，按漂移处理。
    """
    bad = []
    for name, block in jobs_of(text):
        if not live_needle(block, ESP_ACTION):
            continue
        runs = [l for l in block
                if re.match(r"^\s{4}runs-on:", l) and not l.lstrip().startswith("#")]
        if not runs:
            bad.append(f"{rel} job {name} 用 esp-toolchain 但缺 runs-on（镜像不可判）")
            continue
        value = runs[0].split(":", 1)[1].strip().strip('"').strip("'")
        if value != ESP_IMAGE:
            bad.append(
                f"{rel} job {name} 用 esp-toolchain 但 runs-on: {value}"
                f"（须钉 {ESP_IMAGE}；ubuntu-latest 已漂到 Python 3.14，"
                "IDF v5.2.2 构建会红在 esp-idf-sys）"
            )
    return bad


def paths_ignore_problems(text, rel):
    """integration/platforms/hosts 的 push/PR 必须跳过纯文档（文档门在 gate）。

    hosts 批518 从 platforms 拆出时漏进本表（批524）：拆分只搬了 job，没搬"纯文档
    不拉起宿主腿"这条约束——删掉它的 paths-ignore 不会有任何判据报警，只会让每次
    文档提交白等一轮 macOS 执行位。
    """
    if rel.name not in ("integration.yml", "platforms.yml", "hosts.yml"):
        return []
    lines = text.splitlines()
    bad = []
    for trig in ("push", "pull_request"):
        idx = next((i for i, l in enumerate(lines) if l.rstrip() == f"  {trig}:"), None)
        if idx is None:
            bad.append(f"{rel} 缺 {trig} 触发")
            continue
        block = trigger_block(lines, idx)
        missing = [k for k in ("paths-ignore", "rock3-docs/**", "**.md")
                   if not live_needle(block, k)]
        if missing:
            bad.append(f"{rel} {trig} 触发缺 {', '.join(missing)}（纯文档应跳过）")
    return bad


def uses_problems(text, where):
    """逐行核对 action 引用（本地 action 跳过）。"""
    bad = []
    for i, line in enumerate(text.splitlines(), 1):
        m = USES.match(line)
        if not m or m.group(1).startswith(("./", "docker://")):
            continue
        ref = m.group(1)
        if "@" not in ref:
            bad.append(f"{where}:{i} action 未钉版本: {ref}")
            continue
        name, ver = ref.rsplit("@", 1)
        allowed = ACTION_MATRIX.get(name)
        if allowed is None:
            bad.append(f"{where}:{i} action 未在矩阵登记: {ref}")
        elif ver not in allowed:
            bad.append(f"{where}:{i} action 版本漂移: {ref}（允许 {'/'.join(sorted(allowed))}）")
    return bad


def trigger_problems(text, rel):
    """触发面：必须有 on:；push 必须收窄到 branches/tags；publish 必须吃 tag。"""
    bad = []
    if not re.search(r"^on:\s*$", text, re.M):
        bad.append(f"{rel} 缺顶层 on: 触发面")
        return bad
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.rstrip() != "  push:":
            continue
        block = trigger_block(lines, i)
        if not any(re.match(r"^\s+(branches|tags):", b) for b in block):
            bad.append(f"{rel} push 触发缺 branches/tags 范围（全分支推送会白烧 CI）")
        if rel.name == "publish.yml" and not any(
            re.match(r"^\s+tags:", b) for b in block
        ):
            bad.append(f"{rel} 发布面必须由 tag 触发（push.tags 缺失）")
    return bad


CONTINUE_ON_ERROR = re.compile(r"^\s*continue-on-error:\s*(.*)$")


def policy_problems(text, rel):
    """权限与失败显形：最小权限面 + 不得掩码失败。"""
    bad = []
    for i, line in enumerate(text.splitlines(), 1):
        m = CONTINUE_ON_ERROR.match(line)
        if not m:
            continue
        value = m.group(1).strip().strip('"').strip("'").lower()
        if value != "false":
            bad.append(
                f"{rel}:{i} continue-on-error 掩盖失败（{m.group(1).strip() or '空值'}）——红必须显形"
            )
    if not re.search(r"^permissions:\s*$", text, re.M):
        bad.append(f"{rel} 缺顶层 permissions（最小权限面必须显式）")
        return bad
    joined = "\n".join(top_block(text.splitlines(), "permissions"))
    if "write-all" in joined:
        bad.append(f"{rel} permissions 不得 write-all（按需最小授权）")
    if not re.search(r"^\s+contents:\s*read\s*$", joined, re.M):
        bad.append(f"{rel} permissions 缺 contents: read（checkout 最小面）")
    return bad


def _missing(block, rel, job, needles, kind, note):
    """块内缺针点名（批752）：同一行形只写一次，kind 为空即"缺 X"。

    矩阵针与 JOB_STEPS 步骤的文案只差 kind/note 两处；各写一遍会让"补一条针"
    时要同步两处格式。
    """
    return [
        f"{rel} job {job} 缺{kind} {n}（{note}）"
        for n in needles
        if not live_needle(block, n)
    ]


def _chip_matrix(jobs, rel):
    """CHIP_MATRIX 逐腿：缺 job 红；矩阵针与 JOB_STEPS 逐条在场即过。"""
    bad = []
    for job, needles in CHIP_MATRIX.items():
        block = jobs.get(job)
        if block is None:
            bad.append(f"{rel} 缺 job {job}（五芯片验证面被删）")
            continue
        bad.extend(_missing(block, rel, job, needles, "", "五芯片覆盖不得缩水"))
        bad.extend(
            _missing(block, rel, job, JOB_STEPS.get(job, []), "验证步骤", "矩阵腿名存实亡")
        )
    return bad


def _chip_steps(jobs, rel):
    """非矩阵腿（宿主等价/自治/对拍等）的步骤逐条在场——按 JOB_STEPS 全键遍历。"""
    bad = []
    for job, needles in JOB_STEPS.items():
        block = jobs.get(job)
        if job in CHIP_MATRIX or block is None:
            continue
        bad.extend(_missing(block, rel, job, needles, "验证步骤", "判据入口被削"))
    return bad


def chip_problems(text, rel):
    """五芯片验证面：矩阵腿缺一条即红，腿内验证步骤缺一即红。

    JOB_STEPS 的遍历面必须覆盖全部键（批493 根因）：宿主等价面/自治/对拍腿不在
    CHIP_MATRIX 里，此前只按 CHIP_MATRIX 遍历 ⇒ 给它们补的表永远不被检查。
    """
    if rel.name == "hosts.yml":
        # 宿主两腿已独立成册（批518）：判据入口不能因为"job 不在 platforms.yml"而失去
        # 检查（原遍历会 block is None 静默跳过——那正是"补了表却永不生效"的旧病）。
        return _entry_problems(
            text,
            rel,
            {j: JOB_STEPS[j] for j in ("host-windows", "host-macos")},
            "验证步骤",
            "宿主腿判据入口被削",
        )
    if rel.name != "platforms.yml":
        return []
    jobs = dict(jobs_of(text))
    bad = _chip_matrix(jobs, rel)
    bad.extend(_chip_steps(jobs, rel))
    return bad


def _entry_problems(text, rel, table, kind, note):
    """按 job 名钉住入口/脚本的共用判据（缺 job 由 REQUIRED_JOBS 单独点名）。"""
    jobs = dict(jobs_of(text))
    bad = []
    for job, needles in table.items():
        block = jobs.get(job)
        if block is None:
            continue
        for needle in needles:
            if not live_needle(block, needle):
                bad.append(f"{rel} job {job} 缺{kind} {needle}（{note}）")
    return bad


def gate_problems(text, rel):
    """门禁主线判据入口按名钉住：入口被换掉 = 整套门禁空转。"""
    if rel.name != "gate.yml":
        return []
    return _entry_problems(text, rel, GATE_STEPS, "判据入口", "门禁空转")


def coverage_problems(text, rel):
    """覆盖率观测入口按名钉住：数据静默消失比门禁变红更难发现。"""
    if rel.name != "coverage.yml":
        return []
    return _entry_problems(text, rel, COVERAGE_STEPS, "覆盖率入口", "数据静默消失")


def integration_problems(text, rel):
    """集成腿验证脚本按名钉住（缺 job 由 REQUIRED_JOBS 点名，这里只核腿内判据）。"""
    if rel.name != "integration.yml":
        return []
    return _entry_problems(text, rel, INTEGRATION_STEPS, "验证脚本", "腿名存实亡")


def workflow_problems(path, root):
    text = path.read_text(encoding="utf-8")
    rel = path.relative_to(root)
    bad = uses_problems(text, str(rel))
    bad.extend(trigger_problems(text, rel))
    bad.extend(paths_ignore_problems(text, rel))
    bad.extend(chip_problems(text, rel))
    bad.extend(release_problems(text, rel))
    bad.extend(release_artifacts_problems(text, rel))
    bad.extend(anon_problems(text, rel))
    bad.extend(integration_problems(text, rel))
    bad.extend(gate_problems(text, rel))
    bad.extend(coverage_problems(text, rel))
    if not re.search(r"^concurrency:\s*$", text, re.M):
        bad.append(f"{rel} 缺顶层 concurrency（同 ref 并发组）")
    if rel.name == "publish.yml" and not re.search(r"cancel-in-progress:\s*false", text):
        bad.append(f"{rel} 发布面必须 cancel-in-progress: false（发布不可中断）")
    jobs = jobs_of(text)
    if not jobs:
        bad.append(f"{rel} 没有可识别的 job")
    names = {n for n, _ in jobs}
    for job in REQUIRED_JOBS.get(rel.name, ()):
        if job not in names:
            bad.append(f"{rel} 缺 job {job}（覆盖契约被削，改表须同批评审）")
    if len(jobs) > MAX_JOBS:
        bad.append(f"{rel} job 定义 {len(jobs)} > 上限 {MAX_JOBS}（塞不下就拆流水线）")
    for name, block in jobs:
        if not any(re.match(r"^\s{4}timeout-minutes:", l) for l in block):
            bad.append(f"{rel} job {name} 缺 timeout-minutes")
    bad.extend(step_problems(rel, jobs))
    bad.extend(esp_image_problems(text, rel))
    bad.extend(graph_problems(rel, jobs))
    bad.extend(policy_problems(text, rel))
    if rel.name == "buildroot.yml":
        # 镜像面清单双源判等（批480）：paths 与 scope 正则手工维护，漂移会让
        # "改了镜像面却没跑镜像"静默复发——判据住 image_scope.py。
        bad.extend(image_scope.problems(root))
        # 三条 job 的判据入口按名钉住（批492）：入口换成 echo 时 job 仍绿。
        bad.extend(buildroot_steps_problems(text, rel))
    return bad


def missing_workflows(wf_dir):
    """覆盖契约也是文件级：必列 workflow 被整文件删除不能静默（批196 补）。"""
    bad = []
    for name in REQUIRED_JOBS:
        if not (wf_dir / name).is_file():
            bad.append(f"缺 workflow {name}（覆盖契约被削，改表须同批评审）")
    return bad


def audit(root):
    bad = []
    wf_dir = root / ".github" / "workflows"
    files = sorted(wf_dir.glob("*.yml"))
    if not files:
        return ["未找到 .github/workflows/*.yml"]
    bad.extend(missing_workflows(wf_dir))
    for p in files:
        bad.extend(workflow_problems(p, root))
    # Windows 独立工程覆盖账（批738）：每个独立工程要么真编、要么带理由排除。
    bad.extend(windows_scope.problems(root))
    for p in sorted((root / ".github" / "actions").glob("*/action.yml")):
        bad.extend(uses_problems(p.read_text(encoding="utf-8"), str(p.relative_to(root))))
    return bad
