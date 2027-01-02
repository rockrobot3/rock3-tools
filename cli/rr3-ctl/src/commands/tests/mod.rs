// SPDX-License-Identifier: Apache-2.0
//! 派发面单测：命令表可派发、拒应答渲染与 UDS 真往返（渲染形状见同目录 `render.rs`）。

use super::*;

mod flow;
mod render;

#[test]
fn every_dispatchable() {
    for cmd in COMMANDS {
        // 连不上假套接字也应该得到"连接失败"而非"未知命令"——命令面在查询之前已放行
        let err = run(cmd, "/tmp/rr3-ctl-no-such.sock").unwrap_err();
        assert!(!err.contains("未知命令"), "{cmd} 被 COMMANDS 白名单挡住了");
    }
}

#[test]
fn unknown_alternatives() {
    let err = run("nope", "/tmp/t.sock").unwrap_err();
    assert!(
        err.contains("status") && err.contains("reboot"),
        "错误文案没给出可用命令: {err}"
    );
}

/// 拒应答渲染（B44 拆件后的单点）：code/message 都在文案里；字段缺失也要保住
/// "被拒"这一事实；成功信封不干预（走各自 format_*）。
#[test]
fn rejection_code_msg() {
    let env = json!({"error": {"code": 7, "message": "ota 在 M6 前恒拒"}});
    let msg = rr3_ctl_reject("ota", &env).expect("有 error 必渲染");
    assert!(msg.contains("ota 被拒"), "{msg}");
    assert!(msg.contains("code 7"), "{msg}");
    assert!(msg.contains("M6"), "{msg}");
    let bare = json!({"error": {}});
    let msg = rr3_ctl_reject("reboot", &bare).expect("有 error 必渲染");
    assert!(msg.contains("code ?") && msg.ends_with('?'), "{msg}");
    assert!(rr3_ctl_reject("status", &json!({"result": {}})).is_none());
}

#[test]
fn command_whitelist() {
    // 十方法同名对齐（ADR-0010 裁定 2/4/6；含 wiring/contracts/ota-check/cfg）：方法名
    // 漂移在此变红；domain.set 是写口，按安全链评审单列，不在此表
    assert_eq!(
        COMMANDS,
        [
            "status",
            "health",
            "logs",
            "ota",
            "ota-check",
            "counters",
            "reboot",
            "wiring",
            "contracts",
            "cfg"
        ]
    );
}

/// 真往返：起一个假的"最小 rrd"（accept → 读一帧 → 回 canned 应答），
/// run() 走完整 UDS 链路。只验协议面（帧往返、信封分流），渲染另有纯函数用例。
#[cfg(unix)]
mod unix_tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    use std::thread;

    /// 进程号 + 自增计数，免引外部依赖（与 rr-ipc uds 测试同一套命名法）
    fn tmp_sock(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "rr3-ctl-{}-{tag}-{}.sock",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ))
    }

    /// 起 fake rrd：accept 一条连接、读一帧、回 `reply_body`，然后退出线程。
    fn spawn_fake_rrd(reply_body: String) -> String {
        let path = tmp_sock("fake");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("bind 失败");
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept 失败");
            let mut buf = [0u8; 4096];
            // 读到一帧即回（帧长 128 头 + payload；测试体远小于 4096）
            let n = stream.read(&mut buf).expect("读请求失败");
            assert!(n > 128, "首帧应含 128B 头: {n}");
            let payload =
                rr_ipc::rr3_body_encode(rr_ipc::Rr3PayloadType::Response, reply_body.as_bytes());
            let frame = rr_ipc::Rr3Frame {
                header: rr_ipc::Rr3Header {
                    opcode: rr_ipc::opcode::SEND,
                    flags: 0,
                    trace_id: 0,
                    timestamp_ns: 0,
                    src_task: rr_bus::RR3_TASK_RRD,
                    dst_task: 0,
                    payload_len: payload.len() as u32,
                    payload_crc32: rr_ipc::rr3_crc32(&payload),
                },
                payload,
            };
            rr_ipc::rr3_frame_write(&mut stream, &frame).expect("写应答失败");
        });
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn status_rrds_reply() {
        let bus = spawn_fake_rrd(
            json!({"result": {"modules": [{"name": "rr3-sima", "task": 2, "phase": "running"}],
                      "denied_publish": 0}})
            .to_string(),
        );
        let out = run("status", &bus).expect("往返应成功");
        assert!(out.contains("rr3-sima") && out.contains("running"), "{out}");
    }

    #[test]
    fn error_rrd_cli_error() {
        let bus = spawn_fake_rrd(
                json!({"error": {"code": -22, "message": "ota 会写槽位/env/引导，必须显式传 confirm=true"}})
                    .to_string(),
            );
        let err = run("ota", &bus).unwrap_err();
        assert!(
            err.contains("confirm") && err.contains("-22"),
            "错误应带码与文案: {err}"
        );
    }

    #[test]
    fn ota_params_roundtrip_sends_params() {
        let bus = spawn_fake_rrd(
            json!({"result": {"ok": true, "message": "在线下载并验签通过；升级完成"}}).to_string(),
        );
        let out = run_with_params("ota", &bus, json!({"confirm": true, "url": "http://x"}))
            .expect("ota 回执应渲染");
        assert!(out.contains("升级完成"), "{out}");
    }

    #[test]
    fn counters_rrds_reply() {
        let bus = spawn_fake_rrd(
            json!({"result": {"counters": {"rr3-sima/beat_ok": 3, "boots": 1}}}).to_string(),
        );
        let out = run("counters", &bus).expect("往返应成功");
        assert!(
            out.contains("rr3-sima") && out.contains("beat_ok") && out.contains("3"),
            "{out}"
        );
        assert!(out.contains("boots"), "rrd 自有键应入表: {out}");
    }

    #[test]
    fn reboot_rrd_cli_error() {
        let bus = spawn_fake_rrd(
                json!({"error": {"code": -22, "message": "reboot 执行面未解锁（需 cfg(linux) 且 env RR3_REBOOT_OK=1，缺省恒拒）"}})
                    .to_string(),
            );
        let err = run("reboot", &bus).unwrap_err();
        assert!(
            err.contains("-22") && err.contains("RR3_REBOOT_OK"),
            "拒绝应带码与文案: {err}"
        );
    }

    /// wiring 真往返：协议面与渲染面各钉一半（空快照也须给出六段标题）。
    #[test]
    fn wiring_rrds_reply() {
        let bus = spawn_fake_rrd(
            json!({"result": {"available": true, "pins": [], "domains": [], "wires": [],
                              "axis": [], "roles": [], "checks": []}})
            .to_string(),
        );
        let out = run("wiring", &bus).expect("往返应成功");
        assert!(
            out.contains("PINS（0）") && out.contains("CHECKS（pass=0 fail=0 not-applicable=0）"),
            "{out}"
        );
    }
}
