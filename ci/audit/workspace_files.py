#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""伞仓工作区文件枚举单点（ADR-0032 P4）。

为什么单独一件：`base` / `hardware` / `profiles` / `tools` 拆为独立叶子仓后，
伞仓自己的 `git ls-files` 不再列出它们的内容；而 ⑪ 豁免账、⑫ 质量度量、⑯ 行数门
判的是**装配后的产品**。若各步仍只扫伞仓索引，扫面会静默缩水——P4 首跑实测：
⑫ 均值从 2.48 漂到 2.53、Python 度量面打空、⑪ 把仍在场的豁免误报成"源码已无豁免"。

口径：伞仓索引 + 各固定挂载点的已拆叶子仓索引，统一映射成伞仓相对路径。
未拆出的叶（尚无 `.git`）仍由伞仓索引覆盖，不重复计入。输出排序去重。

用法：
  workspace_files.py '*.rs' ['*.py' ...]    # pathspec：无斜杠按文件名匹配，有斜杠按路径匹配
  workspace_files.py                        # 全部文件
退出码：0 = 枚举完成；2 = git 不可用（fail-closed，调用方不得当空面放行）。
"""

import pathlib
import subprocess
import sys


def _git_ls(cwd):
    """单仓索引 → 相对路径列表（`-z` 避开中文名转义）。"""
    out = subprocess.run(
        ["git", "-c", "core.quotepath=false", "ls-files", "-z"],
        cwd=cwd,
        capture_output=True,
        check=False,
    )
    if out.returncode != 0:
        raise OSError(f"git ls-files 失败于 {cwd}: {out.stderr.decode('utf-8', 'replace')}")
    return [p.decode("utf-8", "surrogateescape") for p in out.stdout.split(b"\0") if p]


def _is_repo(path):
    return (path / ".git").exists()


def _match(rel, specs):
    """git pathspec 近似：无斜杠比文件名，有斜杠比路径（`*` 不跨 `/`）。"""
    if not specs:
        return True
    pure = pathlib.PurePosixPath(rel)
    for spec in specs:
        if "/" in spec:
            if pure.match(spec):
                return True
        elif pathlib.PurePosixPath(pure.name).match(spec):
            return True
    return False


def iter_files(root, specs=()):
    """伞仓相对路径列表（含已拆叶子的内容）。"""
    root = pathlib.Path(root)
    found = set(_git_ls(root))
    for mount in sorted(root.iterdir()):
        if not mount.is_dir() or not _is_repo(mount):
            continue
        for rel in _git_ls(mount):
            found.add(f"{mount.name}/{rel}")
    return sorted(rel for rel in found if _match(rel, specs))


def repo_root():
    """当前所在伞仓根（由 cwd 向上找 rock3.toml；找不到退回 git 顶）。"""
    here = pathlib.Path.cwd().resolve()
    for path in (here, *here.parents):
        if (path / "rock3.toml").is_file():
            return path
    out = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=False
    )
    if out.returncode != 0:
        raise OSError("不在伞仓或任何 git 仓库内")
    return pathlib.Path(out.stdout.strip())


def main(argv):
    try:
        if "--repo-root" in argv:
            print(repo_root())
            return 0
        specs = tuple(a for a in argv if not a.startswith("-"))
        for rel in iter_files(repo_root(), specs):
            print(rel)
        return 0
    except OSError as exc:
        print(f"FAIL  工作区文件枚举失败：{exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
