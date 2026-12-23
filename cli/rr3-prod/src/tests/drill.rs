// SPDX-License-Identifier: Apache-2.0
//! host 端全链路演练：工位→扫码→统计→履历→车队→cohort→升级→审计→RMA。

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
    std::fs::write(&cfg, STATION_TOML).unwrap();
    std::fs::write(&recs, rr3_unit_json("RK3A0001", "pi4b-solo", "active")).unwrap();
    std::fs::write(&plan, PLAN_VALID).unwrap();

    let cfg_s = cfg.to_string_lossy().into_owned();
    let scans_s = scans.to_string_lossy().into_owned();
    let recs_s = recs.to_string_lossy().into_owned();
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
    let scan = rr3_arg(&[
        "scan", "--config", &cfg_s, "--sn", "RK3A0001", "--action", "test", "--ledger", &scans_s,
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
    .contains("\"total\":1"));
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
}
