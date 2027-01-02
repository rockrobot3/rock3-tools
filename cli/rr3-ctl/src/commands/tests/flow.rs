// SPDX-License-Identifier: Apache-2.0
//! `flow` 子命令单测：参数解析、列表/详情渲染形状、拒应答与连接失败文案。

use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::flow::{rr3_flow_args, rr3_flow_render, rr3_flow_run};

static RR3_FLOW_TMP: AtomicU64 = AtomicU64::new(1);

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn tmp_json(tag: &str, body: &str) -> String {
    let n = RR3_FLOW_TMP.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "rr3-ctl-flow-{tag}-{}-{n}.json",
        std::process::id()
    ));
    std::fs::write(&p, body).unwrap();
    p.to_string_lossy().into_owned()
}

#[test]
fn args_parse() {
    let (m, p) = rr3_flow_args(&v(&["list"])).unwrap();
    assert_eq!(m, "rr3.ctl.flow.list");
    assert_eq!(p, json!({}));
    let (m, p) = rr3_flow_args(&v(&["get", "--op", "op-1a2b-1"])).unwrap();
    assert_eq!(m, "rr3.ctl.flow.get");
    assert_eq!(p, json!({"operation_id": "op-1a2b-1"}));
}

#[test]
fn args_bad() {
    let e = rr3_flow_args(&[]).unwrap_err();
    assert!(e.contains("list") && e.contains("get"), "{e}");
    assert!(rr3_flow_args(&v(&["list", "x"]))
        .unwrap_err()
        .contains("额外参数"));
    assert!(rr3_flow_args(&v(&["get"])).unwrap_err().contains("--op"));
    assert!(rr3_flow_args(&v(&["get", "--id", "x"]))
        .unwrap_err()
        .contains("未知参数"));
    assert!(rr3_flow_args(&v(&["get", "--op"]))
        .unwrap_err()
        .contains("--op"));
    assert!(rr3_flow_args(&v(&["get", "--op", "-x"]))
        .unwrap_err()
        .contains("--op"));
    assert!(rr3_flow_args(&v(&["ghost"]))
        .unwrap_err()
        .contains("未知 flow 子命令"));
}

#[test]
fn args_params() {
    let body = r#"{"idempotency_key":"turn-key-0001","flow_id":"ota","step":"write_slot"}"#;
    let p = tmp_json("start", body);
    let (m, params) = rr3_flow_args(&v(&["start", "--params", &p])).unwrap();
    assert_eq!(m, "rr3.ctl.flow.start");
    assert_eq!(params["flow_id"], "ota");
    let (m, params) = rr3_flow_args(&v(&["advance", "--params", &p])).unwrap();
    assert_eq!(m, "rr3.ctl.flow.advance");
    assert_eq!(params["idempotency_key"], "turn-key-0001");
    let _ = std::fs::remove_file(&p);
    let e = rr3_flow_args(&v(&["start"])).unwrap_err();
    assert!(e.contains("--params"), "{e}");
    let e = rr3_flow_args(&v(&["start", "--op", "x"])).unwrap_err();
    assert!(e.contains("未知参数"), "{e}");
    let e = rr3_flow_args(&v(&["start", "--params", "-"])).unwrap_err();
    assert!(e.contains("--params"), "{e}");
    let arr = tmp_json("arr", "[1,2]");
    let e = rr3_flow_args(&v(&["start", "--params", &arr])).unwrap_err();
    assert!(e.contains("JSON 对象"), "{e}");
    let _ = std::fs::remove_file(&arr);
    let bad = tmp_json("bad", "{not json");
    let e = rr3_flow_args(&v(&["start", "--params", &bad])).unwrap_err();
    assert!(e.contains("不是合法 JSON"), "{e}");
    let _ = std::fs::remove_file(&bad);
    let e = rr3_flow_args(&v(&["start", "--params", "/tmp/rr3-ctl-no-such.json"])).unwrap_err();
    assert!(e.contains("失败"), "{e}");
}

#[test]
fn render_saved() {
    let env = json!({"result": {
        "idempotent": true,
        "flow": {
            "operation_id": "op-1a2b-1", "flow_id": "ota", "phase": "running",
            "step": "write_slot", "ok": true, "attempt": 1,
            "idempotency_key": "turn-key-0001", "created_ms": 1u64, "updated_ms": 2u64,
            "steps": [{"id": "write_slot", "status": "running"}],
            "result": {}, "next": {"kind": "none", "label": "进行中"}
        }
    }});
    let out = rr3_flow_render("rr3.ctl.flow.start", &env).unwrap();
    assert!(out.contains("operation_id = op-1a2b-1"), "{out}");
    assert!(out.contains("idempotent = yes"), "{out}");
    let out = rr3_flow_render("rr3.ctl.flow.advance", &env).unwrap();
    assert!(out.contains("steps:"), "{out}");
    let bad = json!({"result": {"idempotent": false}});
    assert!(rr3_flow_render("rr3.ctl.flow.start", &bad).is_err());
}

#[test]
fn render_list() {
    let env = json!({"result": {
        "flows": [
            {"operation_id": "op-1a2b-1", "flow_id": "ota", "phase": "running",
             "step": "write_slot", "attempt": 1, "updated_ms": 1700000000000u64},
            {"operation_id": "op-1a2b-2", "flow_id": "wifi_onboard", "phase": "succeeded",
             "step": "done_step", "attempt": 2, "updated_ms": 1700000001000u64}
        ],
        "corrupt": 1,
        "corrupt_files": ["op-deadbeef"]
    }});
    let out = rr3_flow_render("rr3.ctl.flow.list", &env).unwrap();
    assert!(
        out.contains("OPERATION") && out.contains("UPDATED_MS"),
        "{out}"
    );
    assert!(
        out.contains("op-1a2b-1") && out.contains("write_slot"),
        "{out}"
    );
    assert!(
        out.contains("wifi_onboard") && out.contains("succeeded"),
        "{out}"
    );
    assert!(out.contains("损坏文件 1 份: op-deadbeef"), "{out}");
    let empty = json!({"result": {"flows": [], "corrupt": 0}});
    let out = rr3_flow_render("rr3.ctl.flow.list", &empty).unwrap();
    assert!(out.contains("（无流程实例）"), "{out}");
    let bad = json!({"result": {}});
    assert!(rr3_flow_render("rr3.ctl.flow.list", &bad).is_err());
}

#[test]
fn render_get() {
    let none = json!({"result": {"flow": null}});
    assert!(rr3_flow_render("rr3.ctl.flow.get", &none)
        .unwrap()
        .contains("（无此流程实例）"));
    let one = json!({"result": {"flow": {
        "operation_id": "op-1a2b-1", "flow_id": "ota", "phase": "failed", "step": "write_slot",
        "ok": false, "attempt": 2, "idempotency_key": "turn-key-0001",
        "created_ms": 1700000000000u64, "updated_ms": 1700000002000u64,
        "steps": [{"id": "write_slot", "status": "failed"}, {"id": "done_step", "status": "pending"}],
        "result": {"slot": "rr_b"},
        "next": {"kind": "retry", "label": "重试", "error": {"code": "verify_failed",
            "message": "校验失败", "cause": "签名不符", "recoverable": true}}
    }}});
    let out = rr3_flow_render("rr3.ctl.flow.get", &one).unwrap();
    assert!(out.contains("operation_id = op-1a2b-1"), "{out}");
    assert!(out.contains("ok = no"), "{out}");
    assert!(out.contains("attempt = 2"), "{out}");
    assert!(out.contains("idempotency_key = turn-key-0001"), "{out}");
    assert!(
        out.contains("ID") && out.contains("write_slot") && out.contains("failed"),
        "{out}"
    );
    assert!(out.contains("verify_failed"), "{out}");
    let missing = json!({"result": {}});
    assert!(rr3_flow_render("rr3.ctl.flow.get", &missing).is_err());
    let nores = json!({"error": {"code": -2, "message": "x"}});
    assert!(rr3_flow_render("rr3.ctl.flow.list", &nores).is_err());
}

#[test]
fn run_conn_error() {
    let err = rr3_flow_run("/tmp/rr3-ctl-flow-no-such.sock", &v(&["list"])).unwrap_err();
    assert!(err.contains("连接"), "{err}");
    let err = rr3_flow_run("/tmp/x.sock", &v(&["ghost"])).unwrap_err();
    assert!(err.contains("未知 flow 子命令"), "{err}");
}
