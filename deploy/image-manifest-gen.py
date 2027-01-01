#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# 统一镜像清单生成与 Ed25519 签名（S42-5）：从发布制品生成 image-manifest，
# 校验目标/字段/制品 SHA-256/尺寸，按契约签名范围签名并可选调用 rr3-flash verify 自复验。
# 私钥纪律：只读 32 字节种子文件（0600），不打印、不复制、不写入产物。

import argparse
import contextlib
import hashlib
import io
import os
import pathlib
import secrets
import shutil
import stat
import subprocess
import sys
import tempfile
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
CONTRACT = ROOT / "rock3-contracts" / "deploy" / "image-manifest.toml"
DEFAULTS = ROOT / "rock3-tools" / "deploy" / "image-manifest-defaults_gen.toml"
DER_HEAD = bytes.fromhex("302e020100300506032b657004220420")
ZERO = "0" * 64


def die(msg):
    print(f"FAIL  {msg}", file=sys.stderr)
    raise SystemExit(1)


def run(cmd, **kw):
    p = subprocess.run(cmd, capture_output=True, **kw)
    if p.returncode != 0:
        err = p.stderr.decode("utf-8", "replace").strip()
        die(f"命令失败（rc={p.returncode}）: {' '.join(map(str, cmd))}: {err}")
    return p.stdout


def sha_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def tok_ok(s):
    """TOML 标量令牌门（S49-432）：直出无转义，禁引号/反斜杠/控制字符（含换行）；
    非 ASCII 标记词（如中文负向标记）允许。"""
    return bool(s) and all(ord(c) >= 0x20 and ord(c) != 0x7F and c not in '"\\' for c in s)


def rel_ok(s):
    """制品/分区表文件名门：单一路径分量，与 rr3-flash rr3_rel_name_ok 同形。"""
    return (
        tok_ok(s)
        and len(s) <= 128
        and ".." not in s
        and s[0].isascii()
        and s[0].isalnum()
        and all(c.isascii() and (c.isalnum() or c in "._-") for c in s)
    )


def chk_tok(what, s):
    if not tok_ok(s):
        die(f"{what} 非法（须非空、无引号/反斜杠/控制字符）: {s!r}")


def parse_artifact(text, out_dir):
    parts = text.split(":")
    if len(parts) not in (3, 4) or not all(parts[:3]):
        die(f"artifact 形制应为 name:kind:path[:offset]: {text}")
    try:
        off = int(parts[3], 0) if len(parts) == 4 else None
    except ValueError:
        die(f"artifact offset 非整数（十进制或 0x 十六进制）: {parts[3]}")
    if off is not None and (off < 0 or "_" in parts[3]):
        die(f"artifact offset 须为非负整数: {parts[3]}")
    name, kind, rel = parts[0], parts[1], parts[2]
    if not (rel_ok(name) and rel_ok(kind) and rel_ok(rel)):
        die("artifact 字段非法（name/kind/path 须单一路径分量、可打印 ASCII 且不含引号/反斜杠）: " f"{text}")
    p = pathlib.Path(out_dir) / rel
    if p.is_symlink() or not p.is_file():
        die(f"制品不存在或非普通文件（须位于 --out 目录内）: {p}")
    size = p.stat().st_size
    if size == 0:
        die(f"制品为空: {p}")
    return name, kind, rel, sha_file(p), size, off


def load_targets():
    doc = tomllib.loads(CONTRACT.read_text(encoding="utf-8"))
    return {t["id"]: t for t in doc.get("target", [])}


def load_defaults():
    if not DEFAULTS.is_file():
        die(f"目标启动标记默认缺位: {DEFAULTS}（在仓根跑 cd rock3-tools/cli/rr3-codegen && cargo run 重生成）")
    doc = tomllib.loads(DEFAULTS.read_text(encoding="utf-8"))
    if doc.get("schema_version") != 1 or doc.get("schema") != "image-manifest-defaults":
        die("image-manifest-defaults_gen.toml schema 不符（先重跑 rr3-codegen）")
    return doc.get("target", {})


def resolve_markers(args, tdoc, dflt, verify):
    tid = tdoc.get("id")
    bm = args.boot_marker or dflt.get("boot_markers") or verify.get("boot_markers") or []
    nm = args.negative_marker or dflt.get("negative_markers") or verify.get("negative_markers") or []
    if not bm:
        die(f"目标 {tid} 启动标记缺失（契约 [[target]].boot_markers 为空且未传 --boot-marker）")
    if not nm:
        die(f"目标 {tid} 负向标记缺失（契约 [[target]].negative_markers 为空且未传 --negative-marker）")
    return bm, nm


def read_seed(path):
    p = pathlib.Path(path)
    if not p.is_file():
        die(f"密钥种子不存在: {p}")
    if os.name == "posix" and (stat.S_IMODE(p.stat().st_mode) & 0o077):
        die(f"密钥种子权限必须 0600: {p}")
    text = p.read_text(encoding="utf-8").strip()
    if len(text) != 64:
        die("密钥种子必须是 32 字节（64 位 hex）")
    try:
        return bytes.fromhex(text)
    except ValueError:
        die("密钥种子不是合法 hex")


def key_der(seed, tmp):
    der = tmp / "key.der"
    der.write_bytes(DER_HEAD + seed)
    return der


def pub_hex(der):
    out = run(["openssl", "pkey", "-in", str(der), "-inform", "DER", "-pubout", "-outform", "DER"])
    if len(out) < 32:
        die("openssl 公钥导出长度异常")
    return out[-32:].hex()


def sign_hex(der, data, tmp):
    src = tmp / "canon.toml"
    src.write_bytes(data)
    out = run(["openssl", "pkeyutl", "-sign", "-inkey", str(der), "-keyform", "DER", "-rawin", "-in", str(src)])
    if len(out) != 64:
        die("Ed25519 签名长度非 64 字节")
    return out.hex()


def art_block(arts):
    rows = []
    for name, kind, path, sha, size, off in arts:
        rows.append(f'[[artifacts]]\nname = "{name}"\nkind = "{kind}"\npath = "{path}"\nsha256 = "{sha}"\nsize = {size}')
        if off is not None:
            rows[-1] += f"\noffset = {off}"
    return "\n\n".join(rows)


def marker_error(tdoc, xs):
    vb = tdoc.get("verify_boot", "")
    if xs or vb not in ("serial", "serial-ssh"):
        return None
    return f"目标 {tdoc.get('id')} 启动验证（{vb}）需显式 --boot-marker：缺省占位词形不匹配任何真实固件"


def render(args, arts, kid, part, bm_list, nm_list):
    feats = ", ".join(f'"{x}"' for x in args.feature)
    bm = ", ".join(f'"{x}"' for x in bm_list)
    nm = ", ".join(f'"{x}"' for x in nm_list)
    return (
        "schema_version = 1\nschema = \"image-manifest\"\nproduct = \"rockrobot3\"\n"
        f"target = \"{args.target}\"\nsku = \"{args.sku}\"\nversion = \"{args.version}\"\n"
        f"source_commit = \"{args.commit}\"\nfeatures = [{feats}]\nbuilt_at = \"{args.built_at}\"\n"
        "provision_schema = \"1\"\nmin_flasher_version = \"0.1.0\"\n\n"
        f"[toolchain]\nflasher = \"{args.flasher}\"\nversion = \"{args.flasher_version}\"\n\n"
        f"{art_block(arts)}\n\n"
        f"[partition_table]\npath = \"{part[0]}\"\nsha256 = \"{part[1]}\"\n\n"
        f"[signing]\nkey_id = \"{kid}\"\nalgorithm = \"ed25519\"\nsignature = \"\"\n\n"
        f"[verify]\nboot_markers = [{bm}]\nnegative_markers = [{nm}]\n"
        "timeout_s = 90\nsmoke_profile = \"health-status\"\n"
    )


def make_part(args, out_dir):
    if not args.partition_table:
        return "none", ZERO
    p = pathlib.Path(args.partition_table)
    if not rel_ok(p.name):
        die(f"分区表文件名非法（须单一路径分量、可打印 ASCII 且不含引号/反斜杠）: {p.name}")
    q = pathlib.Path(out_dir) / p.name
    if p.resolve() != q.resolve() or q.is_symlink() or not q.is_file():
        die(f"分区表须位于 --out 目录内且为普通文件: {p}（清单按同目录相对名解析）")
    return p.name, sha_file(q)


def check_tokens(args, bm, nm):
    for what, s in (
        ("--version", args.version),
        ("--commit", args.commit),
        ("--built-at", args.built_at),
        ("--sku", args.sku),
        ("--flasher", args.flasher),
        ("--flasher-version", args.flasher_version),
    ):
        chk_tok(what, s)
    for s in list(args.feature) + list(bm) + list(nm):
        chk_tok("feature/标记", s)


def generate(args):
    targets = load_targets()
    if args.target not in targets:
        die(f"未知目标: {args.target}")
    tdoc = targets[args.target]
    verify = tomllib.loads(CONTRACT.read_text(encoding="utf-8")).get("verify", {})
    bm, nm = resolve_markers(args, tdoc, load_defaults().get(args.target, {}), verify)
    err = marker_error(tdoc, bm)
    if err:
        die(err)
    check_tokens(args, bm, nm)
    if not args.artifact:
        die("至少需要一个 --artifact")
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    arts = [parse_artifact(x, out) for x in args.artifact]
    part = make_part(args, out)
    seed = read_seed(args.key_file)
    with tempfile.TemporaryDirectory(prefix="rr3-manifest-") as td:
        tmp = pathlib.Path(td)
        der = key_der(seed, tmp)
        pub = pub_hex(der)
        kid = hashlib.sha256(bytes.fromhex(pub)).hexdigest()[:16]
        raw = render(args, arts, kid, part, bm, nm).encode()
        sig = sign_hex(der, raw, tmp)
        signed = raw.decode().replace('signature = ""', f'signature = "{sig}"', 1)
        mp = out / f"image-manifest-{args.target}.toml"
        mp.write_text(signed, encoding="utf-8")
        print(f"PASS  清单生成并签名: {mp} key_id={kid} artifacts={len(arts)}")
        if args.verify_bin:
            run([args.verify_bin, "verify", "--artifact", str(mp), "--pubkey", pub])
            print(f"PASS  rr3-flash 自复验通过: {mp}")
        return mp, pub


def self_neg(args, out1, kf):
    """S49-432 负例集：非法字段/越界路径须拒（吞掉 FAIL 噪声只判是否拒绝）。"""

    def bad(label, **kw):
        ns = argparse.Namespace(**{**vars(args), **kw})
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                generate(ns)
        except SystemExit:
            return
        die(f"自检负例未拒: {label}")

    bad("绝对路径制品", artifact=[f"app:flash-bin:{out1 / 'app.bin'}:0"])
    bad("路径穿越制品", artifact=["app:flash-bin:../app.bin:0"])
    bad("offset 非整数", artifact=["app:flash-bin:app.bin:abc"])
    bad("offset 负数", artifact=["app:flash-bin:app.bin:-1"])
    bad("标记含引号", boot_marker=['x" y'])
    bad("版本含换行", version="0.0.8\n[signing]")
    bad("分区表在 --out 外", partition_table=str(kf))


def self_defaults(args, tmp):
    out2 = tmp / "out2"
    out2.mkdir()
    (out2 / "app.bin").write_bytes(b"rockrobot3-selftest-app")
    (out2 / "partitions.csv").write_text(
        "nvs,data,nvs,0x9000,0x6000\nspool,data,spool,0x2f0000,0x100000\n"
    )
    args2 = argparse.Namespace(
        **{
            **vars(args),
            "out": str(out2),
            "partition_table": str(out2 / "partitions.csv"),
            "boot_marker": None,
            "negative_marker": None,
        }
    )
    mp2, _ = generate(args2)
    return tomllib.loads(mp2.read_text(encoding="utf-8"))


def self_contract():
    """契约↔生成默认一致性 + 启动标记拦截面自检，返回生成默认表。"""
    defaults = load_defaults()
    for tid, tdoc in load_targets().items():
        d = defaults.get(tid, {})
        if (d.get("boot_markers") != tdoc.get("boot_markers")
                or d.get("negative_markers") != tdoc.get("negative_markers")):
            die(f"自检 {tid} 生成默认标记与契约不一致（先重跑 rr3-codegen）")
    if not marker_error({"id": "rk3566", "verify_boot": "serial"}, None):
        die("自检未拦截 serial 目标缺 --boot-marker")
    if marker_error({"id": "rk3566", "verify_boot": "serial"}, ["Linux version"]):
        die("自检误拦显式 --boot-marker")
    if marker_error({"id": "host-distro", "verify_boot": "health"}, None):
        die("自检误拦 health 目标")
    return defaults


def self_test():
    with tempfile.TemporaryDirectory(prefix="rr3-mgen-test-") as td:
        tmp = pathlib.Path(td)
        seed = secrets.token_bytes(32).hex()
        kf = tmp / "seed.hex"
        kf.write_text(seed + "\n", encoding="utf-8")
        kf.chmod(0o600)
        out1 = tmp / "out"
        out1.mkdir()
        (out1 / "app.bin").write_bytes(b"rockrobot3-selftest-app")
        (out1 / "partitions.csv").write_text("nvs,data,nvs,0x9000,0x6000\nspool,data,spool,0x2f0000,0x100000\n")
        args = argparse.Namespace(
            target="esp32-s3", version="0.0.8", commit="selftest", built_at="2026-12-23T00:00:00Z",
            sku="selftest", key_file=str(kf), out=str(out1),
            partition_table=str(out1 / "partitions.csv"),
            artifact=["app:flash-bin:app.bin:0"], feature=["dialog"],
            boot_marker=[
                "[periph] surface=esp-rs-std",
                "[periph] chip=esp32s3 ",
                "[periph] boot stage=ready",
            ],
            negative_marker=["启动失败", "显式停机"], flasher="esptool", flasher_version="4.8.1",
            verify_bin=None,
        )
        mp, pub = generate(args)
        doc = tomllib.loads(mp.read_text(encoding="utf-8"))
        need = ("schema_version", "schema", "product", "target", "sku", "version", "source_commit",
                "features", "built_at", "toolchain", "artifacts", "partition_table", "signing", "verify",
                "provision_schema", "min_flasher_version")
        miss = [k for k in need if k not in doc]
        if miss:
            die(f"自检清单缺字段: {miss}")
        if doc["verify"]["boot_markers"] != args.boot_marker:
            die(f"自检显式 boot_marker 未替换缺省（实得 {doc['verify']['boot_markers']}）")
        if doc["verify"]["negative_markers"] != args.negative_marker:
            die(f"自检显式 negative_marker 未替换缺省（实得 {doc['verify']['negative_markers']}）")
        defaults = self_contract()
        self_neg(args, out1, kf)
        if doc["artifacts"][0]["path"] != "app.bin":
            die("自检制品 path 须落单一路径分量")
        doc2 = self_defaults(args, tmp)
        if doc2["verify"]["boot_markers"] != defaults["esp32-s3"]["boot_markers"]:
            die(f"自检未用契约默认 boot_markers（实得 {doc2['verify']['boot_markers']}）")
        if doc2["verify"]["negative_markers"] != defaults["esp32-s3"]["negative_markers"]:
            die(f"自检未用契约默认 negative_markers（实得 {doc2['verify']['negative_markers']}）")
        if doc["signing"]["key_id"] != hashlib.sha256(bytes.fromhex(pub)).hexdigest()[:16]:
            die("自检 key_id 不一致")
        canon = mp.read_text(encoding="utf-8")
        sig = doc["signing"]["signature"]
        canon = canon.replace(f'signature = "{sig}"', 'signature = ""', 1)
        with tempfile.TemporaryDirectory() as td2:
            p2 = pathlib.Path(td2)
            spki = bytes.fromhex("302a300506032b6570032100") + bytes.fromhex(pub)
            (p2 / "pub.der").write_bytes(spki)
            (p2 / "canon.toml").write_text(canon, encoding="utf-8")
            (p2 / "sig.bin").write_bytes(bytes.fromhex(sig))
            run(["openssl", "pkeyutl", "-verify", "-pubin", "-inkey", str(p2 / "pub.der"), "-keyform", "DER",
                 "-rawin", "-in", str(p2 / "canon.toml"), "-sigfile", str(p2 / "sig.bin")])
        print("PASS  image-manifest-gen 自检（字段/契约默认标记/key_id/Ed25519 验签）")


def main():
    ap = argparse.ArgumentParser(description="RockRobot3 image-manifest 生成与签名")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--target")
    ap.add_argument("--version")
    ap.add_argument("--commit")
    ap.add_argument("--built-at", default="2026-12-23T00:00:00Z")
    ap.add_argument("--sku", default="default")
    ap.add_argument("--key-file")
    ap.add_argument("--out")
    ap.add_argument("--artifact", action="append", default=[])
    ap.add_argument("--partition-table")
    ap.add_argument("--feature", action="append", default=[])
    ap.add_argument("--boot-marker", action="append")
    ap.add_argument("--negative-marker", action="append")
    ap.add_argument("--flasher", default="esptool")
    ap.add_argument("--flasher-version", default="4.8.1")
    ap.add_argument("--verify-bin")
    args = ap.parse_args()
    if args.self_test:
        self_test()
        return
    missing = [k for k in ("target", "version", "commit", "key_file", "out") if not getattr(args, k)]
    if missing:
        die(f"缺参数: {', '.join('--' + m.replace('_', '-') for m in missing)}")
    if shutil.which("openssl") is None:
        die("缺 openssl（需 Ed25519 raw sign 支持）")
    generate(args)


if __name__ == "__main__":
    main()
