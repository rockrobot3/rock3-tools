// SPDX-License-Identifier: Apache-2.0
//! 内嵌镜像清单契约（S42）：目标能力矩阵、工具链与退出码真值读取。

use toml::Value;

use crate::err::{rr3_err, Rr3Err, RR3_MANIFEST, RR3_TARGET};

pub const RR3_CONTRACT: &str =
    include_str!("../../../../rock3-contracts/deploy/image-manifest.toml");

pub const RR3_BAUD_DEFAULT: u32 = 115_200;

/// 矩阵格：status 只认 supported|na，na 必带非空 reason（R3-a1）。
#[derive(Clone)]
pub struct Rr3Cell {
    pub status: String,
    pub reason: String,
}

pub struct Rr3Target {
    pub id: String,
    pub family: String,
    pub chip: String,
    pub modes: Vec<String>,
    pub backup: String,
    pub verify_boot: String,
    pub verify_baud: u32,
    pub maturity: String,
    pub commands: std::collections::BTreeMap<String, Rr3Cell>,
}

fn rr3_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn rr3_strs(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn rr3_contract_doc() -> Result<Value, Rr3Err> {
    let doc: Value = RR3_CONTRACT.parse().map_err(|e| {
        rr3_err(
            RR3_MANIFEST,
            format!("内嵌 image-manifest 契约解析失败: {e}"),
            "检查 rock3-contracts/deploy/image-manifest.toml",
        )
    })?;
    let schema = doc.get("schema_version").and_then(Value::as_integer);
    let kind = rr3_str(&doc, "schema");
    if schema != Some(1) || kind.as_deref() != Some("image-manifest") {
        return Err(rr3_err(
            RR3_MANIFEST,
            format!("内嵌契约版本不匹配（schema_version={schema:?} schema={kind:?}）"),
            "契约须为 image-manifest schema_version=1",
        ));
    }
    Ok(doc)
}

/// 契约 `verify_baud`：缺省回目标缺省波特率；在场须 1..=u32::MAX 整数（坏值/越界
/// 点名拒，不得静默截断或回落缺省）。
fn rr3_baud_take(v: &Value, id: &str) -> Result<u32, Rr3Err> {
    let Some(raw) = v.get("verify_baud") else {
        return Ok(RR3_BAUD_DEFAULT);
    };
    raw.as_integer()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|b| *b >= 1)
        .ok_or_else(|| {
            rr3_err(
                RR3_MANIFEST,
                format!("契约 target {id} verify_baud 非法（须 1..=u32::MAX 整数）: {raw}"),
                "检查 image-manifest.toml [[target]] verify_baud",
            )
        })
}

fn rr3_target_one(v: &Value) -> Result<Rr3Target, Rr3Err> {
    let Some(id) = rr3_str(v, "id") else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "契约 target 缺 id",
            "检查 image-manifest.toml [[target]]",
        ));
    };
    let verify_baud = rr3_baud_take(v, &id)?;
    Ok(Rr3Target {
        id,
        family: rr3_str(v, "family").unwrap_or_default(),
        chip: rr3_str(v, "chip").unwrap_or_default(),
        modes: rr3_strs(v, "modes"),
        backup: rr3_str(v, "backup").unwrap_or_default(),
        verify_boot: rr3_str(v, "verify_boot").unwrap_or_default(),
        verify_baud,
        maturity: rr3_str(v, "maturity").unwrap_or_default(),
        commands: rr3_commands(v),
    })
}

fn rr3_commands(v: &Value) -> std::collections::BTreeMap<String, Rr3Cell> {
    let mut out = std::collections::BTreeMap::new();
    let Some(tbl) = v.get("commands").and_then(Value::as_table) else {
        return out;
    };
    for (cmd, cell) in tbl {
        out.insert(
            cmd.clone(),
            Rr3Cell {
                status: rr3_str(cell, "status").unwrap_or_default(),
                reason: rr3_str(cell, "reason").unwrap_or_default(),
            },
        );
    }
    out
}

pub fn rr3_targets() -> Result<Vec<Rr3Target>, Rr3Err> {
    let doc = rr3_contract_doc()?;
    let Some(arr) = doc.get("target").and_then(Value::as_array) else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "契约缺 [[target]]",
            "检查 image-manifest.toml",
        ));
    };
    let mut out = Vec::new();
    for v in arr {
        out.push(rr3_target_one(v)?);
    }
    Ok(out)
}

pub fn rr3_target_find(id: &str) -> Result<Rr3Target, Rr3Err> {
    let list = rr3_targets()?;
    list.into_iter().find(|t| t.id == id).ok_or_else(|| {
        rr3_err(
            RR3_TARGET,
            format!("未知目标 {id}"),
            "运行 `rr3-flash targets` 查看支持的目标能力矩阵",
        )
    })
}

pub fn rr3_tools_req() -> Result<(Vec<String>, Vec<String>), Rr3Err> {
    let doc = rr3_contract_doc()?;
    let Some(tc) = doc.get("toolchain") else {
        return Err(rr3_err(
            RR3_MANIFEST,
            "契约缺 [toolchain]",
            "检查 image-manifest.toml",
        ));
    };
    Ok((rr3_strs(tc, "required"), rr3_strs(tc, "optional")))
}

#[cfg(test)]
mod tests {
    use super::{rr3_baud_take, RR3_BAUD_DEFAULT};
    use toml::Value;

    #[test]
    fn baud_missing_default_and_bad_rejected() {
        let v: Value = toml::from_str("id = \"x\"").unwrap();
        assert_eq!(rr3_baud_take(&v, "x").unwrap(), RR3_BAUD_DEFAULT);
        for bad in ["0", "-1", "4294967296", "\"115200\""] {
            let v: Value = toml::from_str(&format!("id = \"x\"\nverify_baud = {bad}")).unwrap();
            let e = rr3_baud_take(&v, "x").unwrap_err();
            assert!(e.msg.contains("verify_baud"), "{bad}: {}", e.msg);
        }
        let v: Value = toml::from_str("id = \"x\"\nverify_baud = 1500000").unwrap();
        assert_eq!(rr3_baud_take(&v, "x").unwrap(), 1_500_000);
    }
}
