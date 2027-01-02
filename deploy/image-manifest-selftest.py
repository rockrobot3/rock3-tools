#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""image-manifest-gen 自检（按职责自 image-manifest-gen.py 拆出，守 400 行管理档）。

主脚本 `--self-test` 动态加载本文件并调 `self_test()`；本文件反向往回加载生成器模块
（文件名含连字符，不能用常规 import）。判据：字段齐全 / 显式标记替换缺省 / 契约默认
标记一致 / 负例集必拒 / 清单落盘不跟预置符号链接 / key_id 与 Ed25519 验签闭环。
"""

import argparse
import contextlib
import hashlib
import importlib.util
import io
import os
import pathlib
import secrets
import tempfile
import tomllib

_GEN = pathlib.Path(__file__).with_name("image-manifest-gen.py")
_spec = importlib.util.spec_from_file_location("rr3_image_manifest_gen", _GEN)
g = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(g)


def self_neg(args, out1, kf):
    """S49-432 负例集：非法字段/越界路径须拒（吞掉 FAIL 噪声只判是否拒绝）。"""

    def bad(label, **kw):
        ns = argparse.Namespace(**{**vars(args), **kw})
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                g.generate(ns)
        except SystemExit:
            return
        g.die(f"自检负例未拒: {label}")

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
    mp2, _ = g.generate(args2)
    return tomllib.loads(mp2.read_text(encoding="utf-8"))


def self_contract():
    """契约↔生成默认一致性 + 启动标记拦截面自检，返回生成默认表。"""
    defaults = g.load_defaults()
    for tid, tdoc in g.load_targets().items():
        d = defaults.get(tid, {})
        if (d.get("boot_markers") != tdoc.get("boot_markers")
                or d.get("negative_markers") != tdoc.get("negative_markers")):
            g.die(f"自检 {tid} 生成默认标记与契约不一致（先重跑 rr3-codegen）")
    if not g.marker_error({"id": "rk3566", "verify_boot": "serial"}, None):
        g.die("自检未拦截 serial 目标缺 --boot-marker")
    if g.marker_error({"id": "rk3566", "verify_boot": "serial"}, ["Linux version"]):
        g.die("自检误拦显式 --boot-marker")
    if g.marker_error({"id": "host-distro", "verify_boot": "health"}, None):
        g.die("自检误拦 health 目标")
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
            boot_marker=["[periph] surface=esp-rs-std", "[periph] chip=esp32s3 ",
                         "[periph] boot stage=ready"],
            negative_marker=["启动失败", "显式停机"], flasher="esptool", flasher_version="4.8.1",
            verify_bin=None,
        )
        victim = tmp / "victim.txt"
        victim.write_text("ORIGINAL", encoding="utf-8")
        mp_path = out1 / "image-manifest-esp32-s3.toml"
        os.symlink(victim, mp_path)
        mp, pub = g.generate(args)
        if victim.read_text(encoding="utf-8") != "ORIGINAL" or mp_path.is_symlink():
            g.die("自检：清单落盘跟随了预置符号链接")
        doc = tomllib.loads(mp.read_text(encoding="utf-8"))
        need = ("schema_version", "schema", "product", "target", "sku", "version", "source_commit",
                "features", "built_at", "toolchain", "artifacts", "partition_table", "signing", "verify",
                "provision_schema", "min_flasher_version")
        miss = [k for k in need if k not in doc]
        if miss:
            g.die(f"自检清单缺字段: {miss}")
        if doc["verify"]["boot_markers"] != args.boot_marker:
            g.die(f"自检显式 boot_marker 未替换缺省（实得 {doc['verify']['boot_markers']}）")
        if doc["verify"]["negative_markers"] != args.negative_marker:
            g.die(f"自检显式 negative_marker 未替换缺省（实得 {doc['verify']['negative_markers']}）")
        defaults = self_contract()
        self_neg(args, out1, kf)
        if doc["artifacts"][0]["path"] != "app.bin":
            g.die("自检制品 path 须落单一路径分量")
        doc2 = self_defaults(args, tmp)
        if doc2["verify"]["boot_markers"] != defaults["esp32-s3"]["boot_markers"]:
            g.die(f"自检未用契约默认 boot_markers（实得 {doc2['verify']['boot_markers']}）")
        if doc2["verify"]["negative_markers"] != defaults["esp32-s3"]["negative_markers"]:
            g.die(f"自检未用契约默认 negative_markers（实得 {doc2['verify']['negative_markers']}）")
        if doc["signing"]["key_id"] != hashlib.sha256(bytes.fromhex(pub)).hexdigest()[:16]:
            g.die("自检 key_id 不一致")
        canon = mp.read_text(encoding="utf-8")
        sig = doc["signing"]["signature"]
        canon = canon.replace(f'signature = "{sig}"', 'signature = ""', 1)
        with tempfile.TemporaryDirectory() as td2:
            p2 = pathlib.Path(td2)
            spki = bytes.fromhex("302a300506032b6570032100") + bytes.fromhex(pub)
            (p2 / "pub.der").write_bytes(spki)
            (p2 / "canon.toml").write_text(canon, encoding="utf-8")
            (p2 / "sig.bin").write_bytes(bytes.fromhex(sig))
            g.run(["openssl", "pkeyutl", "-verify", "-pubin", "-inkey", str(p2 / "pub.der"), "-keyform", "DER",
                   "-rawin", "-in", str(p2 / "canon.toml"), "-sigfile", str(p2 / "sig.bin")])
        print("PASS  image-manifest-gen 自检（字段/契约默认标记/key_id/Ed25519 验签）")


if __name__ == "__main__":
    self_test()
