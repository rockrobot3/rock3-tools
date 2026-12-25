// SPDX-License-Identifier: Apache-2.0
//! 镜像清单解析、制品 SHA-256/尺寸校验与 Ed25519 验签（S42-2）。
//!
//! 清单真值：`rock3-contracts/deploy/image-manifest.toml`；签名覆盖
//! “manifest 原始字节中 signature 值置空”的规范文本，任何篡改 fail-closed。

use std::io::Read;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::err::{rr3_err, Rr3Err, RR3_MANIFEST};
use crate::targets::rr3_contract_doc;

pub const RR3_MANIFEST_MAX: u64 = 1_048_576;

#[derive(Clone)]
pub struct Rr3Artifact {
    pub name: String,
    pub kind: String,
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub offset: Option<u64>,
}

pub struct Rr3Manifest {
    pub raw: String,
    pub dir: PathBuf,
    pub target: String,
    pub version: String,
    pub artifacts: Vec<Rr3Artifact>,
    pub part_path: Option<String>,
    pub part_sha: Option<String>,
    pub algorithm: String,
    pub key_id: String,
    pub signature: String,
}

/// 带帽文本读：unix 侧 `O_NOFOLLOW|O_NONBLOCK` 单次 open（符号链接 open 即
/// ELOOP、FIFO 不阻塞），随后用同一句柄 `fstat` 判普通文件——形制校验与读取
/// 共用一个 fd，无「先 symlink_metadata 再按路径 open」的 TOCTOU 窗（条目1107
/// 同族；清单/公钥/引导配置读面被换链即读穿）。
pub(crate) fn rr3_read_cap(path: &Path, cap: u64) -> Result<String, String> {
    #[cfg(unix)]
    let opened = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
    };
    #[cfg(not(unix))]
    let opened = std::fs::File::open(path);
    let f = opened.map_err(|e| {
        format!(
            "打开 {} 失败: {e}（不是普通文件或为符号链接均拒，防读穿/FIFO/设备阻塞）",
            path.display()
        )
    })?;
    let md = f
        .metadata()
        .map_err(|e| format!("打开 {} 失败: {e}", path.display()))?;
    if !md.is_file() {
        return Err(format!(
            "{} 不是普通文件或为符号链接（拒绝打开，防读穿/FIFO/设备阻塞）",
            path.display()
        ));
    }
    let mut buf = Vec::new();
    f.take(cap.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("读 {} 失败: {e}", path.display()))?;
    if buf.len() as u64 > cap {
        return Err(format!("{} 超过上限 {cap} 字节", path.display()));
    }
    String::from_utf8(buf).map_err(|e| format!("{} 非 UTF-8: {e}", path.display()))
}

/// 制品/镜像打开面（单 fd 形制门）：unix 侧 `O_NOFOLLOW|O_NONBLOCK` 单次 open
/// （符号链接 open 即 ELOOP、FIFO 不阻塞）＋同句柄 `fstat` 判普通文件——形制
/// 校验与后续读取/烧录/读回共用一个 fd，无「先 symlink_metadata 再按路径 open」
/// 的 TOCTOU 窗（条目1117 同族；烧录面被换链即把非清单镜像写进块设备）。
pub(crate) fn rr3_open_art(
    p: &Path,
    code: i32,
    what: &str,
    hint: &str,
) -> Result<std::fs::File, Rr3Err> {
    #[cfg(unix)]
    let opened = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(p)
    };
    #[cfg(not(unix))]
    let opened = std::fs::File::open(p);
    let f = opened.map_err(|e| {
        rr3_err(
            code,
            format!(
                "{what} {} 不可读: {e}（不是普通文件或为符号链接均拒，防读穿/FIFO/设备阻塞）",
                p.display()
            ),
            hint,
        )
    })?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(rr3_err(
            code,
            format!(
                "{what} {} 不是普通文件或为符号链接（拒绝打开，防读穿/FIFO/设备阻塞）",
                p.display()
            ),
            hint,
        ));
    }
    Ok(f)
}

/// 制品/镜像读面形制门：`symlink_metadata` 判普通文件（拒符号链接/FIFO/设备），
/// 返回字节数；`what` 为调用方语义名（镜像/制品），失败文案点名路径。
pub(crate) fn rr3_art_len(p: &Path, code: i32, what: &str, hint: &str) -> Result<u64, Rr3Err> {
    let md = std::fs::symlink_metadata(p)
        .map_err(|e| rr3_err(code, format!("{what} {} 不可读: {e}", p.display()), hint))?;
    if !md.file_type().is_file() {
        return Err(rr3_err(
            code,
            format!(
                "{what} {} 不是普通文件或为符号链接（拒绝打开，防读穿/FIFO/设备阻塞）",
                p.display()
            ),
            hint,
        ));
    }
    Ok(md.len())
}

fn rr3_str(v: &Value, key: &str, ctx: &str) -> Result<String, Rr3Err> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            rr3_err(
                RR3_MANIFEST,
                format!("{ctx} 缺字符串字段 {key}"),
                "对照 rock3-contracts/deploy/image-manifest.toml 修正清单",
            )
        })
}

fn rr3_u64(v: &Value, key: &str, ctx: &str) -> Result<u64, Rr3Err> {
    v.get(key)
        .and_then(Value::as_integer)
        .and_then(|i| u64::try_from(i).ok())
        .ok_or_else(|| {
            rr3_err(
                RR3_MANIFEST,
                format!("{ctx} 缺非负整数字段 {key}"),
                "检查清单字段类型",
            )
        })
}

fn rr3_hex_ok(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn rr3_sha_ok(s: &str) -> bool {
    rr3_hex_ok(s, 64)
}

fn rr3_req_check(doc: &Value) -> Result<(), Rr3Err> {
    let contract = rr3_contract_doc()?;
    let Some(req) = contract
        .get("fields")
        .and_then(|f| f.get("required"))
        .and_then(Value::as_array)
    else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "契约缺 fields.required",
            "检查清单契约",
        ));
    };
    for item in req {
        let key = item.as_str().unwrap_or("");
        if doc.get(key).is_none() {
            return Err(rr3_err(
                RR3_MANIFEST,
                format!("清单缺必需字段 {key}"),
                "对照契约 fields.required 补齐清单",
            ));
        }
    }
    Ok(())
}

/// 清单内相对文件名形制门：只收单一路径分量（首字节字母/数字，后续字母数字/'.'/'-'/'_'，
/// 不得含 `..`、目录分隔、反斜杠、NUL），防清单把读取带出清单所在目录。
pub(crate) fn rr3_rel_name_ok(s: &str) -> bool {
    if s.is_empty() || s.len() > 128 || s.contains("..") {
        return false;
    }
    let bytes = s.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn rr3_art_parse(v: &Value, ctx: &str) -> Result<(String, String, String, String, u64), Rr3Err> {
    Ok((
        rr3_str(v, "name", ctx)?,
        rr3_str(v, "kind", ctx)?,
        rr3_str(v, "path", ctx)?,
        rr3_str(v, "sha256", ctx)?,
        rr3_u64(v, "size", ctx)?,
    ))
}

fn rr3_art_off(v: &Value, ctx: &str) -> Result<Option<u64>, Rr3Err> {
    let Some(raw) = v.get("offset") else {
        return Ok(None);
    };
    raw.as_integer()
        .and_then(|i| u64::try_from(i).ok())
        .map(Some)
        .ok_or_else(|| {
            rr3_err(
                RR3_MANIFEST,
                format!("{ctx} offset 须为非负整数（收到 {raw}）"),
                "offset 用十进制非负整数，缺省须省略该键",
            )
        })
}

fn rr3_art_one(v: &Value, idx: usize) -> Result<Rr3Artifact, Rr3Err> {
    let ctx = format!("artifacts[{idx}]");
    let (name, kind, path, sha256, size) = rr3_art_parse(v, &ctx)?;
    if !rr3_rel_name_ok(&path) || size == 0 || !rr3_sha_ok(&sha256) {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!(
                "{ctx} 字段非法（path 须单一路径分量无 .. 穿越/size=0/sha256 非 64 位小写 hex）"
            ),
            "修正 artifacts 字段",
        ));
    }
    let offset = rr3_art_off(v, &ctx)?;
    Ok(Rr3Artifact {
        name,
        kind,
        path,
        sha256,
        size,
        offset,
    })
}

fn rr3_artifacts(doc: &Value) -> Result<Vec<Rr3Artifact>, Rr3Err> {
    let Some(arr) = doc
        .get("artifacts")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "清单 artifacts 缺失或为空",
            "至少声明一个制品",
        ));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (i, v) in arr.iter().enumerate() {
        out.push(rr3_art_one(v, i)?);
    }
    Ok(out)
}

fn rr3_sign_parse(doc: &Value) -> Result<(String, String, String), Rr3Err> {
    let Some(s) = doc.get("signing").and_then(Value::as_table) else {
        return Err(rr3_err(RR3_MANIFEST, "清单缺 [signing]", "补齐 signing 段"));
    };
    let sv = Value::Table(s.clone());
    Ok((
        rr3_str(&sv, "algorithm", "signing")?,
        rr3_str(&sv, "key_id", "signing")?,
        rr3_str(&sv, "signature", "signing")?,
    ))
}

fn rr3_sign_fields(alg: &str, kid: &str, sig: &str) -> Result<(), Rr3Err> {
    if alg != "ed25519" || !rr3_hex_ok(kid, 16) {
        return Err(rr3_err(
            RR3_MANIFEST,
            "signing 非法（须 ed25519 + 16 位小写 hex key_id）",
            "检查 signing 段",
        ));
    }
    if !sig.is_empty() && !rr3_hex_ok(sig, 128) {
        return Err(rr3_err(
            RR3_MANIFEST,
            "signing.signature 非 128 位小写 hex",
            "重新生成签名或置空后走 --insecure-skip-verify（仅开发）",
        ));
    }
    Ok(())
}

fn rr3_signing(doc: &Value) -> Result<(String, String, String), Rr3Err> {
    let (alg, kid, sig) = rr3_sign_parse(doc)?;
    rr3_sign_fields(&alg, &kid, &sig)?;
    Ok((alg, kid, sig))
}

fn rr3_load_doc(path: &Path) -> Result<(String, Value), Rr3Err> {
    let raw = rr3_read_cap(path, RR3_MANIFEST_MAX).map_err(|e| {
        rr3_err(
            RR3_MANIFEST,
            format!("读清单失败: {e}"),
            "确认 --artifact 指向存在的 image-manifest TOML",
        )
    })?;
    let doc: Value = raw.parse().map_err(|e| {
        rr3_err(
            RR3_MANIFEST,
            format!("清单 TOML 解析失败: {e}"),
            "修正清单语法",
        )
    })?;
    Ok((raw, doc))
}

fn rr3_head(doc: &Value) -> Result<(String, String), Rr3Err> {
    if rr3_str(doc, "schema", "manifest")? != "image-manifest" {
        return Err(rr3_err(
            RR3_MANIFEST,
            "清单 schema 须为 image-manifest",
            "检查清单 schema 字段",
        ));
    }
    Ok((
        rr3_str(doc, "target", "manifest")?,
        rr3_str(doc, "version", "manifest")?,
    ))
}

fn rr3_part_fields(doc: &Value) -> (Option<String>, Option<String>) {
    let t = doc.get("partition_table").and_then(Value::as_table);
    let get = |k: &str| {
        t.and_then(|x| x.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    (get("path"), get("sha256"))
}

pub fn rr3_manifest_load(path: &Path) -> Result<Rr3Manifest, Rr3Err> {
    let (raw, doc) = rr3_load_doc(path)?;
    rr3_req_check(&doc)?;
    let (target, version) = rr3_head(&doc)?;
    let artifacts = rr3_artifacts(&doc)?;
    let (part_path, part_sha) = rr3_part_fields(&doc);
    let (algorithm, key_id, signature) = rr3_signing(&doc)?;
    Ok(Rr3Manifest {
        raw,
        dir: path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf(),
        target,
        version,
        artifacts,
        part_path,
        part_sha,
        algorithm,
        key_id,
        signature,
    })
}
