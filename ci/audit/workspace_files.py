#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""伞仓工作区文件枚举单点（ADR-0032 P4）。

为什么单独一件：`base` / `hardware` / `profiles` / `tools` 拆为独立叶子仓后，
伞仓自己的 `git ls-files` 不再列出它们的内容；而 ⑪ 豁免账、⑫ 质量度量、⑯ 行数门
判的是**装配后的产品**。若各步仍只扫伞仓索引，扫面会静默缩水——P4 首跑实测：
⑫ 均值从 2.48 漂到 2.53、Python 度量面打空、⑪ 把仍在场的豁免误报成"源码已无豁免"。

口径：伞仓索引 + 各固定挂载点的已拆叶子仓索引，统一映射成伞仓相对路径。
挂载点按目录递归发现（P5 起 rock3-modules/ 是管理仓、六个 rr3-* 是二级嵌套叶子仓，
P6 起 rock3-docs/ 同样两级）；未拆出的叶（尚无 `.git`）仍由伞仓索引覆盖，不重复计入。
输出排序去重。

用法：
  workspace_files.py '*.rs' ['*.py' ...]    # pathspec：无斜杠按文件名匹配，有斜杠按路径匹配
  workspace_files.py                        # 全部文件
退出码：0 = 枚举完成；2 = git 不可用（fail-closed，调用方不得当空面放行）。
"""

import os
import pathlib
import subprocess
import sys

# 递归发现挂载点时剪掉的目录：元数据与构建产物永不承载产品源码。
_SKIP_DIRS = {".git", "target", "build", "node_modules", "__pycache__", ".embuild"}


def _git_ls(cwd):
    """单仓索引 → 相对路径列表（`-z` 避开中文名转义）。

    子模块（mode 160000）在父仓索引里只是一个 gitlink，路径上是目录；
    它不是可读文件，跳过——其内容由 `_repo_dirs` 递归进入子仓索引枚举。
    """
    out = subprocess.run(
        ["git", "-c", "core.quotepath=false", "ls-files", "-z", "--stage"],
        cwd=cwd,
        capture_output=True,
        check=False,
    )
    if out.returncode != 0:
        raise OSError(f"git ls-files 失败于 {cwd}: {out.stderr.decode('utf-8', 'replace')}")
    rels = []
    for rec in out.stdout.split(b"\0"):
        if not rec:
            continue
        meta, _, rel = rec.partition(b"\t")
        if meta.split(b" ", 1)[0] == b"160000":
            continue
        rels.append(rel.decode("utf-8", "surrogateescape"))
    return rels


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


def _repo_dirs(root):
    """root 及递归发现的全部嵌套仓库目录（管理仓下的叶子仓是二级挂载）。"""
    root = pathlib.Path(root)
    yield root
    for dirpath, dirnames, _files in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in _SKIP_DIRS)
        path = pathlib.Path(dirpath)
        if path != root and _is_repo(path):
            yield path


def iter_files(root, specs=()):
    """伞仓相对路径列表（含已拆叶子与嵌套叶子的内容）。"""
    root = pathlib.Path(root)
    found = set(_git_ls(root))
    for repo in _repo_dirs(root):
        if repo == root:
            continue
        prefix = repo.relative_to(root).as_posix()
        for rel in _git_ls(repo):
            found.add(f"{prefix}/{rel}")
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
