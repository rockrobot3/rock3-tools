// SPDX-License-Identifier: Apache-2.0
//! host 端全链路演练：工位→扫码→统计→履历→车队→cohort→升级→审计→RMA→批量→供给→产测→装箱。

const PROV_JSON: &str = r#"{"schema":"rock3.provisioning.v1","sku":"pi4b-solo","hw_rev":"revA","sn":"RK3A0001","batch":"B2612","work_order":"WO-001","station":"st-01","channel":"factory","device_key_ref":"sha256:0011223344556677","wifi_mac":"AA:BB:CC:DD:EE:01","factory_profile":"pi-periph-base","test_limits_profile":"pi4b-full","calibration_timestamp":1798000000,"calibration_version":"1.0.0","calibration":{"oled_contrast":128}}"#;

const TEST_JSON: &str = r#"{"schema":"rock3.factory-tests.v1","sku":"pi4b-solo","sn":"RK3A0001","station":"ft-01","test_limits_profile":"pi4b-full","started_unix":1798000000,"finished_unix":1798000042,"overall":"pass","items":[{"name":"audio.loopback","kind":"auto","verdict":"pass","measured":0.021,"unit":"rms"}]}"#;

use super::prod::rr3_unit_json;
use super::rr3_tmp;
use super::upgrade::PLAN_VALID;
use super::STATION_TOML;
use crate::args::rr3_dispatch;

fn rr3_arg(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|s| s.to_string()).collect()
}

#[test]
fn host_chain_drill() {
    let dir = rr3_tmp("drill");
    let cfg = dir.join("station.toml");
    let scans = dir.join("scan.jsonl");
    let recs = dir.join("records.jsonl");
    let fleet = dir.join("fleet.json");
    let cohort = dir.join("cohort.json");
    let plan = dir.join("plan.json");
    let rmas = dir.join("rma.jsonl");
    let audits = dir.join("audit.jsonl");
    let unit = dir.join("unit.json");
    std::fs::write(&cfg, STATION_TOML).unwrap();
    std::fs::write(&unit, rr3_unit_json("RK3A0001", "pi4b-solo", "active")).unwrap();
    std::fs::write(&plan, PLAN_VALID).unwrap();

    let cfg_s = cfg.to_string_lossy().into_owned();
    let scans_s = scans.to_string_lossy().into_owned();
    let recs_s = recs.to_string_lossy().into_owned();
    let unit_s = unit.to_string_lossy().into_owned();
    let fleet_s = fleet.to_string_lossy().into_owned();
    let cohort_s = cohort.to_string_lossy().into_owned();
    let plan_s = plan.to_string_lossy().into_owned();
    let rmas_s = rmas.to_string_lossy().into_owned();
    let audits_s = audits.to_string_lossy().into_owned();

    assert!(
        rr3_dispatch(&rr3_arg(&["station", "check", "--config", &cfg_s]))
            .unwrap()
            .contains("工位 PASS")
    );
    assert!(rr3_dispatch(&rr3_arg(&[
        "unit",
        "add",
        "--records",
        &recs_s,
        "--file",
        &unit_s,
    ]))
    .unwrap()
    .contains("履历登记 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "unit",
        "event",
        "--records",
        &recs_s,
        "--sn",
        "RK3A0001",
        "--kind",
        "tested",
        "--station",
        "st-01",
        "--result",
        "pass",
        "--ts",
        "1798000050",
    ]))
    .unwrap()
    .contains("履历事件 PASS"));
    let scan = rr3_arg(&[
        "scan", "--config", &cfg_s, "--sn", "RK3A0001", "--action", "test", "--ledger", &scans_s,
        "--audit", &audits_s,
    ]);
    assert!(rr3_dispatch(&scan).unwrap().contains("扫码 PASS"));
    assert_eq!(rr3_dispatch(&scan).unwrap_err().code, "usage");
    assert!(
        rr3_dispatch(&rr3_arg(&["stats", "--ledger", &scans_s, "--json"]))
            .unwrap()
            .contains("\"total\":1")
    );
    assert!(rr3_dispatch(&rr3_arg(&[
        "fleet",
        "export",
        "--records",
        &recs_s,
        "--out",
        &fleet_s,
    ]))
    .unwrap()
    .contains("车队清单 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "cohort", "select", "--fleet", &fleet_s, "--status", "active", "--limit", "1", "--out",
        &cohort_s,
    ]))
    .unwrap()
    .contains("cohort PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "upgrade",
        "step",
        "--plan",
        &plan_s,
        "--stage",
        "full",
        "--status",
        "passed",
        "--failures",
        "0",
    ]))
    .unwrap()
    .contains("升级步骤 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "audit", "permit", "--role", "test", "--action", "scan", "--json",
    ]))
    .unwrap()
    .contains("\"allowed\":true"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "audit", "add", "--ledger", &audits_s, "--actor", "op-01", "--role", "test", "--action",
        "scan", "--target", "RK3A0001", "--result", "allow",
    ]))
    .unwrap()
    .contains("审计登记 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "audit", "verify", "--ledger", &audits_s, "--json",
    ]))
    .unwrap()
    .contains("\"total\":3"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "rma",
        "add",
        "--records",
        &rmas_s,
        "--rma-id",
        "RMA-2026-0001",
        "--sn",
        "RK3A0001",
        "--reason",
        "periph_fault",
        "--operator",
        "op-01",
    ]))
    .unwrap()
    .contains("返修登记 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "rma",
        "fault",
        "--records",
        &rmas_s,
        "--rma-id",
        "RMA-2026-0001",
        "--code",
        "AUDIO_LOOP",
        "--operator",
        "op-01",
    ]))
    .unwrap()
    .contains("故障码登记 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "rma",
        "close",
        "--records",
        &rmas_s,
        "--rma-id",
        "RMA-2026-0001",
        "--operator",
        "op-02",
        "--status",
        "closed",
    ]))
    .unwrap()
    .contains("返修关闭 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "rma",
        "show",
        "--records",
        &rmas_s,
        "--rma-id",
        "RMA-2026-0001",
        "--json",
    ]))
    .unwrap()
    .contains("\"status\":\"closed\""));
    assert!(rr3_dispatch(&rr3_arg(&[
        "rma",
        "list",
        "--records",
        &rmas_s,
        "--sn",
        "RK3A0001",
        "--json",
    ]))
    .unwrap()
    .contains("\"count\":1"));
    let bplan = dir.join("batch-plan.txt");
    let bstate = dir.join("batch.json");
    std::fs::write(&bplan, "RK3A0001\n").unwrap();
    let bplan_s = bplan.to_string_lossy().into_owned();
    let bstate_s = bstate.to_string_lossy().into_owned();
    assert!(rr3_dispatch(&rr3_arg(&[
        "batch", "init", "--plan", &bplan_s, "--state", &bstate_s,
    ]))
    .unwrap()
    .contains("items=1"));
    assert!(
        rr3_dispatch(&rr3_arg(&["batch", "next", "--state", &bstate_s]))
            .unwrap()
            .contains("批量领取 PASS")
    );
    assert!(rr3_dispatch(&rr3_arg(&[
        "batch", "finish", "--state", &bstate_s, "--sn", "RK3A0001", "--status", "passed",
    ]))
    .unwrap()
    .contains("批量回写 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "batch", "summary", "--state", &bstate_s, "--json",
    ]))
    .unwrap()
    .contains("\"passed\":1"));
    let prov = dir.join("prov.json");
    let provs = dir.join("prov.jsonl");
    let ft = dir.join("ft.json");
    let tests = dir.join("tests.jsonl");
    let packing = dir.join("packing.json");
    std::fs::write(&prov, PROV_JSON).unwrap();
    std::fs::write(&ft, TEST_JSON).unwrap();
    let prov_s = prov.to_string_lossy().into_owned();
    let provs_s = provs.to_string_lossy().into_owned();
    let ft_s = ft.to_string_lossy().into_owned();
    let tests_s = tests.to_string_lossy().into_owned();
    let packing_s = packing.to_string_lossy().into_owned();
    assert!(
        rr3_dispatch(&rr3_arg(&["provision", "check", "--file", &prov_s,]))
            .unwrap()
            .contains("供给记录校验 PASS")
    );
    assert!(rr3_dispatch(&rr3_arg(&[
        "provision",
        "add",
        "--records",
        &provs_s,
        "--file",
        &prov_s,
    ]))
    .unwrap()
    .contains("供给登记 PASS"));
    let cal = dir.join("cal.json");
    let cal_s = cal.to_string_lossy().into_owned();
    assert!(rr3_dispatch(&rr3_arg(&[
        "provision",
        "export",
        "--records",
        &provs_s,
        "--sn",
        "RK3A0001",
        "--out",
        &cal_s,
    ]))
    .unwrap()
    .contains("校准导出 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "provision",
        "restore",
        "--backup",
        &cal_s,
        "--records",
        &provs_s,
        "--sn",
        "RK3A0001",
    ]))
    .unwrap()
    .contains("校准恢复 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "test",
        "add",
        "--records",
        &tests_s,
        "--file",
        &ft_s,
    ]))
    .unwrap()
    .contains("产测登记 PASS"));
    let yield_out = rr3_dispatch(&rr3_arg(&[
        "test",
        "yield",
        "--records",
        &tests_s,
        "--provisions",
        &provs_s,
        "--json",
    ]))
    .unwrap();
    assert!(yield_out.contains("\"fpy_bp\":10000"));
    assert!(yield_out.contains("\"versions\""));
    assert!(rr3_dispatch(&rr3_arg(&[
        "pack",
        "list",
        "--provisions",
        &provs_s,
        "--tests",
        &tests_s,
        "--out",
        &packing_s,
    ]))
    .unwrap()
    .contains("装箱清单 PASS: count=1"));
    let pack_scans = dir.join("pack-scan.jsonl");
    let pack_scans_s = pack_scans.to_string_lossy().into_owned();
    assert!(rr3_dispatch(&rr3_arg(&[
        "pack",
        "scan",
        "--packing",
        &packing_s,
        "--sn",
        "RK3A0001",
        "--ledger",
        &pack_scans_s,
    ]))
    .unwrap()
    .contains("装箱扫码 PASS: sn=RK3A0001"));
    let labels = dir.join("labels.json");
    let labels_s = labels.to_string_lossy().into_owned();
    assert!(rr3_dispatch(&rr3_arg(&[
        "label",
        "export",
        "--records",
        &recs_s,
        "--out",
        &labels_s,
    ]))
    .unwrap()
    .contains("标签导出 PASS: count=1"));
    let bak = dir.join("backup.json");
    let restored = dir.join("restored.jsonl");
    let bak_s = bak.to_string_lossy().into_owned();
    let restored_s = restored.to_string_lossy().into_owned();
    assert!(rr3_dispatch(&rr3_arg(
        &["backup", "--source", &scans_s, "--out", &bak_s,]
    ))
    .unwrap()
    .contains("记录备份 PASS"));
    assert!(rr3_dispatch(&rr3_arg(&[
        "restore",
        "--backup",
        &bak_s,
        "--out",
        &restored_s,
    ]))
    .unwrap()
    .contains("记录恢复 PASS"));
    assert_eq!(
        std::fs::read_to_string(&restored).unwrap(),
        std::fs::read_to_string(&scans).unwrap()
    );
}
