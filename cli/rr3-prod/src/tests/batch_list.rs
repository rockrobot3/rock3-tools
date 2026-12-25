// SPDX-License-Identifier: Apache-2.0
//! 批量条目列表与 Running 停留时长/租约提示测试（N-15）。

use super::rr3_tmp;
use crate::args::rr3_dispatch;

fn rr3_args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn batch_list_running_detail() {
    let dir = rr3_tmp("batchlist");
    let plan = dir.join("plan.txt");
    let state = dir.join("batch.json");
    std::fs::write(&plan, "RK3A0001\n").unwrap();
    let plan_s = plan.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    rr3_dispatch(&rr3_args(&[
        "batch", "init", "--plan", &plan_s, "--state", &state_s,
    ]))
    .unwrap();
    rr3_dispatch(&rr3_args(&["batch", "next", "--state", &state_s])).unwrap();
    let list = rr3_args(&[
        "batch", "list", "--state", &state_s, "--status", "Running", "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&rr3_dispatch(&list).unwrap()).unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert_eq!(v["items"][0]["sn"], "RK3A0001");
    assert!(v["items"][0]["dwell_secs"].as_u64().is_some());
    assert_eq!(v["items"][0]["lease_secs"], 30);
    assert_eq!(v["items"][0]["lease_expired"], false);
    let txt = rr3_dispatch(&rr3_args(&[
        "batch", "list", "--state", &state_s, "--status", "running",
    ]))
    .unwrap();
    assert!(
        txt.contains("RK3A0001")
            && txt.contains("dwell_s=")
            && txt.contains("lease_s=30")
            && txt.contains("finish"),
        "{txt}"
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let stale = dir.join("stale.json");
    let doc = serde_json::json!({
        "schema": "rock3.batch.v1",
        "items": [{
            "sn": "RK3A0002",
            "status": "running",
            "attempts": 1,
            "running_since_unix": now.saturating_sub(120),
        }],
    });
    std::fs::write(&stale, doc.to_string()).unwrap();
    let stale_s = stale.to_string_lossy().into_owned();
    let sv: serde_json::Value = serde_json::from_str(
        &rr3_dispatch(&rr3_args(&["batch", "list", "--state", &stale_s, "--json"])).unwrap(),
    )
    .unwrap();
    assert_eq!(sv["items"][0]["lease_expired"], true);
    assert!(sv["items"][0]["dwell_secs"].as_u64().unwrap() >= 120);
    let stxt = rr3_dispatch(&rr3_args(&["batch", "list", "--state", &stale_s])).unwrap();
    assert!(
        stxt.contains("超租约") && stxt.contains("RK3A0002"),
        "{stxt}"
    );
    let bogus = rr3_args(&["batch", "list", "--state", &state_s, "--status", "bogus"]);
    assert_eq!(rr3_dispatch(&bogus).unwrap_err().code, "usage");
    rr3_dispatch(&rr3_args(&[
        "batch", "finish", "--state", &state_s, "--sn", "RK3A0001", "--status", "passed",
    ]))
    .unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    assert!(saved["items"][0].get("running_since_unix").is_none());
}
