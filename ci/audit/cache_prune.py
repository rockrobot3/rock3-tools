#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""缓存出清（批727）：按「无生产者键前缀」清单删除 GitHub Actions 缓存。

为什么需要：公开仓缓存预算 10 GB，满额后 `actions/cache` 写入**静默失败**，run
仍绿而构建退化为冷编。GitHub 的 7 天 LRU 会自然驱逐，但等待期里新键可能被挤掉；
本工具只删**清单里列出的键前缀**——政策显式、每条带理由。不做按年龄的通用清扫：
低频但仍在用的工具链缓存（br-dl / esp）会被误删，代价是下次全量重下。

清单行形 `<键前缀> | <理由>`；`#` 注释与空行跳过，理由不许空。
用法：cache_prune.py --repo <owner/name> [--list <文件>] [--dry-run] [--self-test]
环境：GITHUB_TOKEN（需 actions: write）——CI 用 `${{ github.token }}`，不落盘。
退出码：0 成功（含无匹配）/ 1 删除失败或 API 错误 / 2 用法或凭据缺失。
"""

import json
import os
import sys
import urllib.error
import urllib.request

LIST = "rock3-tools/ci/baseline/cache-prune.txt"
API = "https://api.github.com/repos/{repo}/actions/caches"


def parse_rules(text):
    """清单文本 → [(前缀, 理由)]；空前缀/空理由/重复前缀即 ValueError。"""
    rules, seen = [], set()
    for no, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = [p.strip() for p in line.split("|", 1)]
        if len(parts) != 2 or not parts[0] or not parts[1]:
            raise ValueError(f"{LIST}:{no} 行形不合（应为 <键前缀> | <理由>）")
        if parts[0] in seen:
            raise ValueError(f"{LIST}:{no} 重复前缀 {parts[0]}")
        seen.add(parts[0])
        rules.append((parts[0], parts[1]))
    if not rules:
        raise ValueError(f"{LIST} 没有任何规则（空清单 = 门禁失效）")
    return rules


def matching(caches, rules):
    """命中清单前缀的缓存条目（保留原序）。"""
    prefixes = [p for p, _ in rules]
    return [c for c in caches if any(str(c.get("key", "")).startswith(p) for p in prefixes)]


def fmt(total_bytes):
    """字节 → GB 两位小数（与 ci-status 的 CACHE 行同口径）。"""
    return f"{total_bytes / 1e9:.2f}"


def summarize(caches):
    """(条数, 总字节) —— 出清前后各取一次。"""
    return len(caches), sum(int(c.get("size_in_bytes", 0)) for c in caches)


def _api(method, url, token, body=None):
    """最小 REST 调用；非 2xx 把响文体带回错误串（不静默）。"""
    req = urllib.request.Request(url, method=method, data=body)
    req.add_header("Authorization", f"Bearer {token}")
    req.add_header("Accept", "application/vnd.github+json")
    req.add_header("X-GitHub-Api-Version", "2022-11-28")
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            raw = resp.read()
    except urllib.error.HTTPError as e:
        detail = e.read().decode("utf-8", "replace")[:300]
        raise RuntimeError(f"{method} {url} → HTTP {e.code}: {detail}") from e
    except urllib.error.URLError as e:
        raise RuntimeError(f"{method} {url} → {e.reason}") from e
    return json.loads(raw) if raw else {}


def list_caches(repo, token, page=1, out=None):
    """分页取全量缓存（per_page=100；GitHub 单仓上限远小于 10 页）。"""
    out = [] if out is None else out
    doc = _api("GET", f"{API.format(repo=repo)}?per_page=100&page={page}", token)
    items = doc.get("actions_caches") or []
    out.extend(items)
    total = int(doc.get("total_count", len(out)))
    if items and len(out) < total and page < 10:
        return list_caches(repo, token, page + 1, out)
    return out


def prune(repo, rules, token, dry_run):
    """列出 → 命中 → 删除 → 复列；返回退出码。"""
    before = list_caches(repo, token)
    hits = matching(before, rules)
    n0, b0 = summarize(before)
    print(f"缓存出清：现有 {n0} 条 / {fmt(b0)} GB；命中清单 {len(hits)} 条")
    for c in hits:
        print(f"  命中 {fmt(int(c.get('size_in_bytes', 0)))} GB  {c.get('key')}  "
              f"（末次访问 {str(c.get('last_accessed_at', ''))[:10]}）")
    if dry_run:
        print("缓存出清：dry-run，未删除")
        return 0
    failed = 0
    for c in hits:
        try:
            _api("DELETE", f"{API.format(repo=repo)}/{c['id']}", token)
        except RuntimeError as e:
            failed += 1
            print(f"FAIL  删除 {c.get('key')} 失败：{e}")
    after = list_caches(repo, token)
    n1, b1 = summarize(after)
    print(f"缓存出清：删除 {len(hits) - failed}/{len(hits)} 条；现 {n1} 条 / {fmt(b1)} GB"
          f"（释放 {fmt(max(0, b0 - b1))} GB）")
    return 1 if failed else 0


def _self_test():
    """纯判据五例：清单解析 / 前缀命中 / 空清单拒 / 坏行拒 / 汇总（不触网）。"""
    ok = 0

    def case(name, cond):
        nonlocal ok
        print(("PASS  " if cond else "FAIL  ") + "cache_prune/" + name)
        ok += 0 if cond else 1

    rules = parse_rules("# 注释\n\nesp-Linux-esp32- | 旧键无生产者\n")
    check = [
        {"key": "esp-Linux-esp32-v0.17.1", "size_in_bytes": 2_700_000_000},
        {"key": "esp-ubuntu24-esp32-v0.17.1", "size_in_bytes": 2_700_000_000},
        {"key": "v0-rust-gate", "size_in_bytes": 500_000_000},
    ]
    hits = matching(check, rules)
    case("前缀命中且不误伤", [c["key"] for c in hits] == ["esp-Linux-esp32-v0.17.1"])
    case("汇总口径", summarize(hits) == (1, 2_700_000_000))
    case("GB 两位小数", fmt(2_700_000_000) == "2.70")
    for name, text in (("空清单拒", "# 只有注释\n"), ("坏行拒", "no-reason\n")):
        try:
            parse_rules(text)
            case(name, False)
        except ValueError:
            case(name, True)
    return 0 if ok == 0 else 1


def main():
    args = sys.argv[1:]
    if "--self-test" in args:
        return _self_test()
    repo = args[args.index("--repo") + 1] if "--repo" in args else ""
    path = args[args.index("--list") + 1] if "--list" in args else LIST
    if not repo:
        print("cache_prune: 必须给 --repo <owner/name>", file=sys.stderr)
        return 2
    token = os.environ.get("GITHUB_TOKEN", "")
    if not token:
        print("cache_prune: 缺 GITHUB_TOKEN（需 actions: write）", file=sys.stderr)
        return 2
    try:
        rules = parse_rules(open(path, encoding="utf-8").read())
    except (OSError, ValueError) as e:
        print(f"cache_prune: 清单不可用：{e}", file=sys.stderr)
        return 2
    try:
        return prune(repo, rules, token, "--dry-run" in args)
    except RuntimeError as e:
        print(f"FAIL  缓存出清失败：{e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
