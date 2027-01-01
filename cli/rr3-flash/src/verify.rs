// SPDX-License-Identifier: Apache-2.0
//! 制品完整性（SHA-256/尺寸）与清单 Ed25519 验签（S42-2）。

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::err::{rr3_err, Rr3Err, RR3_INTEGRITY};
use crate::manifest::{rr3_open_art, rr3_read_cap, Rr3Artifact, Rr3Manifest};

/// 验签公钥环境变量键（`--pubkey` 缺省来源）。
const RR3_PUBKEY_ENV: &str = "RR3_FLASH_PUBKEY";

pub struct Rr3Check {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// 公钥环境裁决（单一读点）：未设 → `Ok(None)`；已设但空/空白/非 UTF-8 →
/// 点名拒，不静默当"未设"（旧 `.ok()` 会把坏值折叠成"缺验签公钥"，运维去补变量
/// 而变量其实已设成坏值）。
pub(crate) fn rr3_pubkey_env(raw: Option<OsString>) -> Result<Option<String>, Rr3Err> {
    let Some(os) = raw else {
        return Ok(None);
    };
    let Some(s) = os.to_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("环境变量 {RR3_PUBKEY_ENV} 已设置但为空或非 UTF-8"),
            "设为 64 位 hex 公钥或公钥文件路径，或改用 --pubkey",
        ));
    };
    Ok(Some(s.to_string()))
}

fn rr3_pubkey_load(arg: Option<&str>) -> Result<Option<String>, Rr3Err> {
    let raw = if let Some(a) = arg {
        Some(a.trim().to_string())
    } else {
        rr3_pubkey_env(std::env::var_os(RR3_PUBKEY_ENV))?
    };
    let Some(s) = raw.as_deref() else {
        return Ok(None);
    };
    if (s.len() == 64) & s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(Some(s.to_string()));
    }
    let p = Path::new(s);
    let text = rr3_read_cap(p, 4096).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("读公钥失败: {e}"),
            "--pubkey 传 64 位 hex 或公钥文件路径",
        )
    })?;
    Ok(Some(text.trim().to_string()))
}

fn rr3_canon(raw: &str, sig: &str) -> Result<String, Rr3Err> {
    let needle = format!("signature = \"{sig}\"");
    if raw.matches(&needle).count() != 1 {
        return Err(rr3_err(
            RR3_INTEGRITY,
            "无法唯一定位签名行（signature 值须与 signing.signature 一致）",
            "重新生成清单，避免手改签名段",
        ));
    }
    Ok(raw.replacen(&needle, "signature = \"\"", 1))
}

fn rr3_sig_verify(m: &Rr3Manifest, pubhex: &str) -> Result<(), Rr3Err> {
    let pk = rr_ota::sign::rr3_pubkey_parse(pubhex).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("公钥非法: {e}"),
            "传合法 Ed25519 公钥",
        )
    })?;
    let kid = rr_ota::sign::rr3_hex_encode(&rr_ota::sign::rr3_key_id(&pk));
    if kid != m.key_id {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("key_id 不匹配（清单={}，公钥派生={kid}）", m.key_id),
            "使用清单声明的签名公钥",
        ));
    }
    let sig_bytes = rr_ota::sign::rr3_signature_parse(&m.signature).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("签名非法: {e}"),
            "检查 signing.signature",
        )
    })?;
    let canon = rr3_canon(&m.raw, &m.signature)?;
    let vk = VerifyingKey::from_bytes(&pk)
        .map_err(|e| rr3_err(RR3_INTEGRITY, format!("公钥不是合法点: {e}"), "检查公钥"))?;
    vk.verify_strict(canon.as_bytes(), &Signature::from_bytes(&sig_bytes))
        .map_err(|e| {
            rr3_err(
                RR3_INTEGRITY,
                format!("Ed25519 验签失败: {e}"),
                "清单被篡改或公钥不匹配",
            )
        })
}

fn rr3_sign_check(
    m: &Rr3Manifest,
    skip: bool,
    pub_arg: Option<&str>,
) -> Result<Option<String>, Rr3Err> {
    if skip {
        eprintln!(
            "rr3-flash 红色告警: --insecure-skip-verify 跳过签名校验，仅限开发，禁止用于发布/产线"
        );
        return Ok(Some("insecure-skip-verify".to_string()));
    }
    if m.signature.is_empty() {
        return Err(rr3_err(
            RR3_INTEGRITY,
            "清单未签名（signing.signature 为空）",
            "使用发布签名清单；开发可用 --insecure-skip-verify 并接受红色告警",
        ));
    }
    if m.algorithm != "ed25519" {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!("不支持的签名算法 {}", m.algorithm),
            "仅支持 ed25519",
        ));
    }
    let Some(pubhex) = rr3_pubkey_load(pub_arg)? else {
        return Err(rr3_err(
            RR3_INTEGRITY,
            "缺验签公钥",
            "传 --pubkey <hex|文件> 或设置 RR3_FLASH_PUBKEY",
        ));
    };
    rr3_sig_verify(m, &pubhex)?;
    Ok(Some(m.key_id.clone()))
}

/// 制品摘要与尺寸同 fd 现算（S49-430）：形制门 `rr3_open_art` 拿到的句柄直接读到尾，
/// 不再丢句柄后按路径重开——否则校验与读摘要之间被换链/FIFO 会读穿或挂死
/// （与 manifest.rs「形制校验与后续读取共用一个 fd」同纪律）。
pub(crate) fn rr3_art_digest(f: &mut std::fs::File) -> std::io::Result<([u8; 32], u64)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    f.seek(SeekFrom::Start(0))?;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
    }
    Ok((h.finalize().into(), total))
}

/// 同 fd 摘要/尺寸与清单条目比对（S49-446 抽公共）：现算 SHA-256 与字节数，
/// 与清单声明逐项判等；返回（摘要, 字节数）供回执/后续复核复用。
pub(crate) fn rr3_art_match(
    f: &mut std::fs::File,
    a: &Rr3Artifact,
    what: &str,
) -> Result<([u8; 32], u64), Rr3Err> {
    let (hash, size) = rr3_art_digest(f).map_err(|e| {
        rr3_err(
            RR3_INTEGRITY,
            format!("{what} {} 不可读: {e}", a.name),
            "确认制品随清单同目录存在且可读",
        )
    })?;
    let got = rr_ota::sign::rr3_hex_encode(&hash);
    if size != a.size || got != a.sha256 {
        return Err(rr3_err(
            RR3_INTEGRITY,
            format!(
                "制品 {} 校验失败（声明 {}B/{}，实得 {size}B/{got}）",
                a.name, a.size, a.sha256
            ),
            "重新拉取/构建制品；禁止跳过完整性校验",
        ));
    }
    Ok((hash, size))
}

fn rr3_art_check(m: &Rr3Manifest) -> Result<Vec<Rr3Check>, Rr3Err> {
    let mut out = Vec::with_capacity(m.artifacts.len());
    for a in &m.artifacts {
        let path = m.dir.join(&a.path);
        let what = format!("制品 {}", a.name);
        let mut f = rr3_open_art(
            &path,
            RR3_INTEGRITY,
            &what,
            "确认制品随清单同目录存在且为普通文件",
        )?;
        let (hash, size) = rr3_art_match(&mut f, a, "制品")?;
        out.push(Rr3Check {
            name: a.name.clone(),
            path: path.display().to_string(),
            size,
            sha256: rr_ota::sign::rr3_hex_encode(&hash),
        });
    }
    Ok(out)
}

pub fn rr3_manifest_verify(
    m: &Rr3Manifest,
    skip: bool,
    pub_arg: Option<&str>,
) -> Result<(Vec<Rr3Check>, Option<String>), Rr3Err> {
    let sign = rr3_sign_check(m, skip, pub_arg)?;
    let checks = rr3_art_check(m)?;
    Ok((checks, sign))
}
