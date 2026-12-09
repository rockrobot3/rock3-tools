#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""发布/部署面模块清单一致性对拍（批250，2026-11-28）。

为什么需要它：模块清单现在有四处"同一事实的不同写法"——
  · 仓内真值：rock3-modules/rr3-*/module.toml（rock3-tools/ci/lib/runtime-members.sh 派生）；
  · 发布策略：workflow_release.PUBLISH_MODULES 与 publish.yml 的构建循环；
  · 镜像面：stage-image.sh 的两处装机循环、image-smoke.sh 的起齐断言；
  · 板侧包：pack-bundle.sh / pack-arm64.sh 按真值派生、brain 例外。
任一处偷跑，CI 仍绿而某个载体静默缺件（缺失只在真板装上才暴露）。本脚本只做
一件事：把这些集合逐项对拍，缺/多都点名；并核对真值面自身成对——模块 crate
（Cargo.toml）漏写 module.toml 时它对所有派生的载体都不可见。**判据是集合相等**，不是"包含"——
新增模块不入选发布集，必须显式改策略，不许默默漏。

用法：
  release_sets.py [--root DIR]       对拍，一致退 0，不一致逐项点名退 1
  release_sets.py --self-test        正/负例夹具自检（不读仓、不编译）
"""

import argparse
import pathlib
import re
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

from workflow_release import PUBLISH_MODULES  # noqa: E402
from release_sets_checks import check, summary

FIX_FILES = {
    ".github/workflows/publish.yml": """jobs:
  build:
    steps:
      - run: |
          for m in @MODS@; do
            echo "$m"
          done
""",
    "rock3-tools/deploy/stage-image.sh": """for m in @MODS@; do
  test -x "$rel/rr3-$m"
done
for m in @MODS@; do
  cp "$rel/rr3-$m" "$pay/"
done
""",
    "rock3-tools/deploy/image-smoke.sh": """for m in @MODS@; do
  grep -q "spawn rr3-$m pid=" /tmp/rrd.log && n=$((n+1))
done
[ "$n" -eq @N@ ] && ok=1
""",
    "rock3-tools/deploy/pack-bundle.sh": """. "$ROOT/rock3-tools/ci/lib/runtime-members.sh"
mods=$(rr3_modules "$ROOT") || die "真值缺席"
for m in $mods; do
  if [ "$m" = brain ]; then
    continue
  fi
done
""",
    "rock3-tools/deploy/pack-arm64.sh": """. rock3-tools/ci/lib/runtime-members.sh
mods=$(rr3_modules .) || { echo "真值缺席" >&2; exit 2; }
for m in $mods; do
  if [ "$m" = brain ]; then
    continue
  fi
done
""",
    ".github/workflows/buildroot.yml": """jobs:
  image:
    steps:
      - run: |
          pack=rr3-pack
          "$pack" --print-slots --repo "$PWD" --profile distro > /tmp/rr3-slots.txt
          while IFS= read -r m; do
            if [ "$m" = "rr3-brain" ]; then
              continue
            fi
            echo "$m"
          done < /tmp/rr3-slots.txt
      - run: |
          if ! grep -qx 'rr3-brain' /tmp/rr3-slots.txt; then
            exit 0
          fi
          d=/tmp/br-out/images/rr3-modules/rr3-brain
          echo "$d"
      - run: bash rock3-tools/ci/platform/buildroot-image-check.sh /tmp/br-out/images /tmp/br-out/host /tmp/rr3-slots.txt
""",
    "rock3-profiles/variants/distro.toml": """# 夹具：镜像装配对拍对象
[enabled_slots]
rr3-act = ["act.servo"]
rr3-brain = ["cognition.dialog"]
rr3-connect = ["net.wifi"]
rr3-interact = ["ui.face"]
rr3-sense = ["audio.capture"]
rr3-power = ["power.battery"]
""",
}


def _fixture(tmp, mods=("act", "brain", "connect", "interact", "sense", "power")):
    """按给定真值铺最小夹具（只含被核文件，不含真实源码）。"""
    root = pathlib.Path(tmp)
    for m in mods:
        d = root / "rock3-modules" / f"rr3-{m}"
        d.mkdir(parents=True, exist_ok=True)
        (d / "module.toml").write_text(f'[module]\nname = "rr3-{m}"\n', encoding="utf-8")
        (d / "Cargo.toml").write_text(f'[package]\nname = "rr3-{m}"\n', encoding="utf-8")
        (d / "src").mkdir(exist_ok=True)
        (d / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
    for rel, body in FIX_FILES.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(body.replace("@MODS@", " ".join(PUBLISH_MODULES)).replace("@N@", str(len(PUBLISH_MODULES))), encoding="utf-8")
    return root


def _expect(bad, needle, label):
    if any(needle in b for b in bad):
        print(f"PASS  自检：{label} 被点名")
        return True
    print(f"FAIL  自检：{label} 未点名（实见 {bad or '空'}）")
    return False


def _mutation_cases(root, base):
    """七条清单漂移负例：各改一处 token，必须逐条点名（批437 起）。"""
    ok = True
    cases = (
        ("publish.yml", "power", "publish.yml", "发布循环漏件"),
        ("stage-image.sh", "sense", "stage-image.sh", "镜像装机漏件"),
        ("image-smoke.sh", "connect", "image-smoke.sh", "起齐循环漏件"),
        ("pack-arm64.sh", "brain", "pack-arm64.sh", "派生脚本失去 brain 例外"),
        ("pack-bundle.sh", "brain", "pack-bundle.sh", "派生脚本失去 brain 例外"),
        ("buildroot.yml", "brain", "brain 装配步", "rock3 镜像缺 brain 专属步"),
        ("distro.toml", "brain", "发布策略", "distro 装配单与发布策略漂移"),
    )
    for name, token, needle, label in cases:
        root_m = _mutate(root, pathlib.Path(base) / f"m-{name}", name, token)
        ok &= _expect(check(root_m), needle, label)
    return ok


def _special_cases(root, base):
    """六条机制负例：槽位清单被拆、断言脱钩、新模块未入策略（两断言）、缺 module.toml、阈值遮蔽。"""
    ok = True
    # 批356 机制负例：装配与断言都吃装配单槽位清单——任一环被拆即红。
    root_s = _copy(root, pathlib.Path(base) / "slots-gone")
    f = root_s / ".github/workflows/buildroot.yml"
    f.write_text(
        f.read_text(encoding="utf-8").replace("--print-slots", "--no-slots"),
        encoding="utf-8",
    )
    ok &= _expect(check(root_s), "print-slots", "镜像装配退回手抄")
    root_d = _copy(root, pathlib.Path(base) / "assert-detached")
    f = root_d / ".github/workflows/buildroot.yml"
    f.write_text(
        f.read_text(encoding="utf-8").replace(
            "/tmp/br-out/host /tmp/rr3-slots.txt", "/tmp/br-out/host"
        ),
        encoding="utf-8",
    )
    ok &= _expect(check(root_d), "镜像断言未吃槽位清单", "断言集与装配集脱钩")
    root_g = _fixture(pathlib.Path(base) / "new-mod",
                      ("act", "brain", "connect", "interact", "sense", "power", "guard"))
    bad_g = check(root_g)
    ok &= _expect(bad_g, "发布策略", "新增模块未入发布策略")
    ok &= _expect(bad_g, "同批改三处", "漂移报错自带改法")
    root_p = _copy(root, pathlib.Path(base) / "pair")
    ghost = root_p / "rock3-modules" / "rr3-ghost"
    (ghost / "src").mkdir(parents=True, exist_ok=True)
    (ghost / "Cargo.toml").write_text(
        '[package]\nname = "rr3-ghost"\n', encoding="utf-8")
    (ghost / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
    ok &= _expect(check(root_p), "缺 module.toml", "模块 crate 漏写 module.toml")
    root_c = _copy(root, pathlib.Path(base) / "masked")
    f = root_c / "rock3-tools/deploy/image-smoke.sh"
    f.write_text(f.read_text(encoding="utf-8").replace(
        '[ "$n" -eq 6 ] && ok=1',
        '[ "$n" -eq 9 ] && ok=1\n[ "$unrelated" -eq 6 ]'), encoding="utf-8")
    ok &= _expect(check(root_c), "起齐断言", "阈值漂移被无关 -eq 6 遮蔽")
    return ok


def selftest():
    """正例（夹具应零问题）+ 十三条负例（各改一处，必须被点名）。"""
    ok = True
    with tempfile.TemporaryDirectory() as base:
        root = _fixture(pathlib.Path(base) / "ok")
        bad = check(root)
        if bad:
            print(f"FAIL  自检：正例不该有问题，实见 {bad}")
            ok = False
        else:
            print("PASS  自检：正例零问题")
        ok &= _mutation_cases(root, base)
        ok &= _special_cases(root, base)
    print("PASS  发布面清单自检通过（1 正例 / 13 负例）" if ok else "FAIL  发布面清单自检未通过")
    return 0 if ok else 1


def _copy(root, dst, mutate=None):
    """复制夹具到 dst；mutate=(文件名片段, 模块名) 时削掉该名（模拟清单漂移）。"""
    for rel in FIX_FILES:
        p = dst / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        text = (root / rel).read_text(encoding="utf-8")
        if mutate and mutate[0] in rel:
            text = re.sub(r"\b" + mutate[1] + r"\b", "", text)
        p.write_text(text, encoding="utf-8")
    for p in list(root.glob("rock3-modules/rr3-*/*.toml")) + list(root.glob("rock3-modules/rr3-*/src/main.rs")):
        d = dst / p.parent.relative_to(root)
        d.mkdir(parents=True, exist_ok=True)
        (d / p.name).write_text(p.read_text(encoding="utf-8"), encoding="utf-8")
    return dst


def _mutate(root, dst, name, token):
    """复制夹具并削掉目标文件里的一个模块名（模拟漂移），返回新根。"""
    return _copy(root, dst, (name, token))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=".")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        return selftest()
    root = pathlib.Path(a.root).resolve()
    bad = check(root)
    for b in bad:
        print("FAIL  " + b)
    if bad:
        print(f"FAIL  发布/部署面清单漂移 {len(bad)} 处（清单真值见 rock3-tools/ci/lib/runtime-members.sh）")
        return 1
    print(summary(root))
    return 0


if __name__ == "__main__":
    sys.exit(main())
