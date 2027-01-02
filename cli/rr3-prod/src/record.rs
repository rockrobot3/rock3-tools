// SPDX-License-Identifier: Apache-2.0
//! 产测/老化记录公共形制门（自 `factory.rs` / `aging.rs` 去重）：身份五键、
//! 时间窗、overall=Pass 不得夹 Fail、operator/note/unit 长度上限；纯函数零 IO。

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::factory::{rr3_slug_ok, Overall};
use crate::scan::rr3_sn_ok;
use crate::station::{rr3_station_id_ok, RR3_SKUS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Skip,
}

pub(crate) fn rr3_op_ok(op: &Option<String>) -> bool {
    op.as_ref()
        .is_none_or(|o| !o.is_empty() & (o.chars().count() <= 32))
}

pub(crate) fn rr3_note_ok(note: &Option<String>) -> bool {
    note.as_ref()
        .is_none_or(|n| !n.is_empty() & (n.chars().count() <= 128))
}

pub(crate) fn rr3_unit_ok(unit: &Option<String>) -> bool {
    unit.as_ref().is_none_or(|u| u.chars().count() <= 16)
}

pub(crate) fn rr3_ident_ok(
    schema: &str,
    want: &str,
    sku: &str,
    sn: &str,
    station: &str,
    profile: &str,
) -> bool {
    [
        schema == want,
        RR3_SKUS.contains(&sku),
        rr3_sn_ok(sn),
        rr3_station_id_ok(station),
        (1..=64).contains(&profile.chars().count()),
    ]
    .into_iter()
    .all(|x| x)
}

pub(crate) trait Rr3RecHead {
    fn rr3_schema(&self) -> &str;
    fn rr3_sku(&self) -> &str;
    fn rr3_sn(&self) -> &str;
    fn rr3_station(&self) -> &str;
    fn rr3_profile(&self) -> &str;
}

macro_rules! rr3_rec_head {
    ($ty:ty) => {
        impl crate::record::Rr3RecHead for $ty {
            fn rr3_schema(&self) -> &str {
                &self.schema
            }
            fn rr3_sku(&self) -> &str {
                &self.sku
            }
            fn rr3_sn(&self) -> &str {
                &self.sn
            }
            fn rr3_station(&self) -> &str {
                &self.station
            }
            fn rr3_profile(&self) -> &str {
                &self.test_limits_profile
            }
        }
    };
}

pub(crate) use rr3_rec_head;

pub(crate) fn rr3_head_ok<T: Rr3RecHead>(rec: &T, want: &str) -> bool {
    rr3_ident_ok(
        rec.rr3_schema(),
        want,
        rec.rr3_sku(),
        rec.rr3_sn(),
        rec.rr3_station(),
        rec.rr3_profile(),
    )
}

pub(crate) fn rr3_summary_doc(
    schema: &str,
    bp_key: &str,
    total: u64,
    pass: u64,
    fail: u64,
    quar: u64,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("schema".into(), json!(schema));
    m.insert("total".into(), json!(total));
    m.insert("pass".into(), json!(pass));
    m.insert("fail".into(), json!(fail));
    m.insert("quarantine".into(), json!(quar));
    m.insert(bp_key.into(), json!(pass.saturating_mul(10000) / total));
    m
}

pub(crate) fn rr3_fail_ok(overall: Overall, any_fail: bool) -> bool {
    !((overall == Overall::Pass) & any_fail)
}

pub(crate) fn rr3_metric_ok(name: &str, unit: &Option<String>) -> bool {
    rr3_slug_ok(name) & rr3_unit_ok(unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    #[test]
    fn ident_fields_bounds() {
        assert!(rr3_ident_ok(
            "rock3.aging.v1",
            "rock3.aging.v1",
            "pi4b-solo",
            "RK3A0001",
            "aging-01",
            "default"
        ));
        assert!(!rr3_ident_ok(
            "rock3.aging.v1",
            "rock3.factory-tests.v1",
            "pi4b-solo",
            "RK3A0001",
            "aging-01",
            "default"
        ));
        assert!(!rr3_ident_ok(
            "rock3.aging.v1",
            "rock3.aging.v1",
            "pi4b-solo",
            "bad-sn",
            "aging-01",
            "default"
        ));
        assert!(!rr3_ident_ok(
            "rock3.aging.v1",
            "rock3.aging.v1",
            "pi4b-solo",
            "RK3A0001",
            "aging-01",
            ""
        ));
    }

    #[test]
    fn pass_with_fail_rejected() {
        assert!(rr3_fail_ok(Overall::Pass, false));
        assert!(!rr3_fail_ok(Overall::Pass, true));
        assert!(rr3_fail_ok(Overall::Fail, true));
    }

    #[test]
    fn optional_shape_bounds() {
        assert!(rr3_op_ok(&None));
        assert!(rr3_op_ok(&s("op")));
        assert!(!rr3_op_ok(&s("")));
        assert!(!rr3_op_ok(&s(&"x".repeat(33))));
        assert!(rr3_note_ok(&s(&"x".repeat(128))));
        assert!(!rr3_note_ok(&s(&"x".repeat(129))));
        assert!(rr3_unit_ok(&s(&"u".repeat(16))));
        assert!(!rr3_unit_ok(&s(&"u".repeat(17))));
        assert!(rr3_metric_ok("rms", &s("dB")));
        assert!(!rr3_metric_ok("中文", &s("dB")));
    }
}
