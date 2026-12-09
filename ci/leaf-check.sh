#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# tools 叶子仓独立门禁（ADR-0032 P4）。
# rock3-tools/ci/check.sh 是**伞仓**判据（读 rock3-base/、rock3-modules/、rock3-docs/ 等固定挂载点），
# 不能兼任叶门禁；本文件只判 tools 仓自己能判的面：
#   脚本语法（bash -n）、Python 语法、TOML/JSON 可解析、必需件在位、追踪面无本机绝对路径。
# 不编译 Cargo 工程：tools 各 crate 以 ../../../rock3-base/... 路径依赖 base 叶，
# 只能在伞仓挂载下编译，编译面由伞仓 ④ 与 base 叶门禁覆盖。
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." && pwd)" || {
  echo "ERROR: 无法定位 tools 仓根" >&2
  exit 1
}
fail=0

if ! command -v python3 >/dev/null 2>&1; then
  echo "FAIL  tools 叶门禁需要 python3" >&2
  exit 1
fi

if python3 - "$root" <<'PY'
import json
import pathlib
import sys
import tomllib

root = pathlib.Path(sys.argv[1])
bad = []
for path in sorted(root.rglob("*.toml")):
    if "target" in path.parts:
        continue
    try:
        tomllib.loads(path.read_text(encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001
        bad.append(f"{path.relative_to(root)}: {exc}")
for path in sorted(root.rglob("*.json")):
    if "target" in path.parts:
        continue
    try:
        json.loads(path.read_text(encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001
        bad.append(f"{path.relative_to(root)}: {exc}")

required = (
    "README.md",
    "ci/check.sh",
    "ci/leaf-check.sh",
    "ci/lib/check_lib.sh",
    "ci/steps/5.sh",
    "ci/audit/md_prose.py",
    "ci/audit/path_scan.py",
    "cli/rr3-ctl/Cargo.toml",
    "sim/rr3-sim/Cargo.toml",
    "harness/rr3-sentinel-harness/Cargo.toml",
)
for rel in required:
    path = root / rel
    if not path.is_file() or path.stat().st_size == 0:
        bad.append(f"缺少或为空: {rel}")

if bad:
    print("\n".join(f"  {item}" for item in bad))
    sys.exit(1)
print("PASS  tools 仓 TOML/JSON 可解析，必需件在位")
PY
then
  :
else
  echo "FAIL  tools 仓结构与语法"
  fail=1
fi

# bash -n：只解析不执行，扫全部追踪脚本（target 下的构建拷贝不算）。
sh_bad=0
while IFS= read -r -d '' f; do
  if ! bash -n "$f"; then
    echo "FAIL  bash -n: ${f#"$root"/}"
    sh_bad=1
  fi
done < <(find "$root" -name '*.sh' -not -path '*/target/*' -print0 | sort -z)
if [ "$sh_bad" -eq 0 ]; then
  echo "PASS  tools 仓 shell 语法"
else
  fail=1
fi

# Python 语法：用 compile() 只解析，不落 __pycache__。
if python3 - "$root" <<'PY'
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
bad = 0
for path in sorted(root.rglob("*.py")):
    if "target" in path.parts:
        continue
    try:
        compile(path.read_text(encoding="utf-8"), str(path), "exec")
    except SyntaxError as exc:
        print(f"FAIL  python 语法: {path.relative_to(root)}:{exc.lineno}: {exc.msg}")
        bad += 1
if bad:
    sys.exit(1)
print("PASS  tools 仓 Python 语法")
PY
then
  :
else
  fail=1
fi

if git -C "$root" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  # 两个检测器、⑬ 步骤体与本门禁自身持有被禁模式串（自检夹具/判据），
  # 与伞仓 ⑬ 排除 self 同口径。
  if git -C "$root" grep -IE -n \
      -e '/Users/[A-Za-z0-9._-]+/' \
      -e 'trae_projects' \
      -e 'C:\\\\Users\\\\' \
      -- . ':(exclude)ci/audit/commit_msg_audit.py' \
          ':(exclude)ci/audit/path_scan.py' \
          ':(exclude)ci/steps/13.sh' \
          ':(exclude)ci/leaf-check.sh' >/dev/null 2>&1; then
    echo "FAIL  tools 仓追踪面含本机绝对路径"
    fail=1
  else
    echo "PASS  tools 仓追踪面无本机绝对路径"
  fi

  # 仓面卫生：拆叶后伞仓 ⑬ 只看得见伞仓自己的索引，这三条由本仓自审。
  hy_bad=0
  hy_out="$(git -C "$root" ls-files | grep -E '(^|/)(target|build|node_modules)/' | head -5)"
  if [ -n "$hy_out" ]; then
    echo "FAIL  tools 仓追踪面含构建目录（target/build/node_modules）:"
    printf '%s\n' "$hy_out"
    hy_bad=1
  fi
  hy_out="$(git -C "$root" status --porcelain --untracked-files=normal -- '*.rs' '*.toml' '*.py' '*.html' '*.sh' | grep '^??' | head -5)"
  if [ -n "$hy_out" ]; then
    echo "FAIL  tools 仓源码未入册（度量/构建会漏）:"
    printf '%s\n' "$hy_out"
    hy_bad=1
  fi
  hy_out="$(git -C "$root" -c core.quotepath=false ls-files '*.sh' | while IFS= read -r f; do
    LC_ALL=C awk -v F="$f" '
      { line=$0; sub(/^[ \t]+/,"",line); if (line ~ /^#/) next }
      match($0, /\$[A-Za-z_][A-Za-z0-9_]*/) {
        nxt = substr($0, RSTART+RLENGTH, 1);
        if (nxt != "" && nxt !~ /^[ -~]$/) print F ": " $0;
      }' "$root/$f" 2>/dev/null
  done | head -5)"
  if [ -n "$hy_out" ]; then
    echo "FAIL  tools 仓 shell 变量展开后紧跟非 ASCII（bash 3.2 下 unbound，须写 \${name}）:"
    printf '%s\n' "$hy_out"
    hy_bad=1
  fi
  if [ "$hy_bad" -eq 0 ]; then
    echo "PASS  tools 仓面卫生（无构建目录/无未入册源码/无展开截断）"
  else
    fail=1
  fi
else
  echo "FAIL  tools 仓不在 git 工作树内（门禁拒绝在无法核对的面放行）"
  fail=1
fi

if [ "$fail" -eq 0 ]; then
  echo "PASS  tools 叶子仓独立门禁通过"
else
  echo "FAIL  tools 叶子仓独立门禁存在失败项" >&2
fi
exit "$fail"
