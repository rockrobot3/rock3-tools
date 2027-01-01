// SPDX-License-Identifier: Apache-2.0
//! 渲染面单测：各应答 `format_*` 的人读形状判据（按命令族分组）。
//!
//! 与同目录 `mod.rs`（派发面 + UDS 真往返）分居两册：本册只碰纯函数，进程外无依赖。

use super::super::render::{
    cell, format_cfg, format_counters, format_health, format_logs, format_reboot, format_status,
    render_table,
};
use super::*;

#[test]
fn table_ragged() {
    let out = render_table(&["a", "b"], &[vec!["1".into(), "2".into(), "3".into()]]);
    assert!(out.contains('3'), "多余单元格不得 panic 且须渲染: {out}");
}

#[test]
fn status_denied_pub() {
    let env = json!({"result": {"modules": [
            {"name": "rr3-long-name", "task": 2, "phase": "running"},
            {"name": "rr3-a", "task": 3, "phase": "registered"}
        ], "denied_publish": 7, "fan_dropped": 3, "fan_write_timeout": 2, "beat_rejected": 1,
        "log_sink": "on",
        "log_sink_path": "/run/rock3-ipc.sock.log/rrd.log",
        "log_sink_max_us": 1200, "log_sink_slow": 0,
        "ctr_store": "dead", "ctr_store_fails": 3,
        "ctr_store_err": "建数据目录 /dev/null/rr3 失败: Not a directory",
        "boot": "tier=rk3566 chip=rk3566 profile=rock3-zero3 modules=5"}});
    let out = format_status(&env).unwrap();
    // 列宽由最长名字决定：短行必须被补齐到同一列位（NAME 列宽 13 = "rr3-long-name"）
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "NAME           TASK  PHASE");
    assert_eq!(lines[1], "rr3-long-name  2     running");
    assert_eq!(lines[2], "rr3-a          3     registered");
    assert_eq!(lines[3], "denied_publish = 7");
    assert_eq!(lines[4], "fan_dropped = 3", "广播积压丢帧必须可读");
    assert_eq!(
        lines[5], "fan_write_timeout = 2",
        "fanout 写超时必须可读（慢消费者点名另一半）"
    );
    assert_eq!(
        lines[6], "beat_rejected = 1",
        "拒心跳累计必须可读（日志节流后的数字面）"
    );
    assert_eq!(lines[7], "log_sink = on", "落盘状态必须可读（on/off/dead）");
    assert_eq!(
        lines[8], "log_sink_path = /run/rock3-ipc.sock.log/rrd.log",
        "落盘路径必须可读（远程取证位）"
    );
    assert_eq!(
        lines[9], "log_write = max_us=1200 slow=0",
        "落盘阻塞窗必须可读（峰值与慢写计数）"
    );
    assert_eq!(
        lines[10], "ctr_store = dead",
        "计数落盘执行面存亡必须可读（off/on/dead）"
    );
    assert_eq!(
        lines[11], "ctr_store_fails = 3",
        "计数落盘连续失败次数必须可读（在位但写不进去的判据）"
    );
    assert_eq!(
        lines[12], "ctr_store_err = 建数据目录 /dev/null/rr3 失败: Not a directory",
        "最近错误必须可读（远程诊断不必翻会被轮转的日志）"
    );
    assert!(
        lines[13].starts_with("boot = tier=rk3566"),
        "装配摘要必须可读（远程诊断首要上下文）: {out}"
    );
}

/// 计数落盘无故障（批610）：`ctr_store_fails = 0` 显式可见（"确认无失败"，
/// 不是缺行），且不渲染空的 `ctr_store_err`。
#[test]
fn status_ctr_ok() {
    let env = json!({"result": {"modules": [], "denied_publish": 0,
        "ctr_store": "on", "ctr_store_fails": 0, "boot": "b"}});
    let out = format_status(&env).unwrap();
    assert!(out.contains("ctr_store_fails = 0"), "{out}");
    assert!(
        !out.contains("ctr_store_err"),
        "无失败不渲染空错误行: {out}"
    );
}

#[test]
fn status_null_mark() {
    let env = json!({"result": {"modules": [], "denied_publish": 0, "boot": null}});
    let out = format_status(&env).unwrap();
    assert!(
        out.contains("boot = ?"),
        "未定格的装配摘要须显式可见: {out}"
    );
}

#[test]
fn status_says_no_reg() {
    let env = json!({"result": {"modules": [], "denied_publish": 0}});
    let out = format_status(&env).unwrap();
    assert_eq!(
        out, "NAME  TASK  PHASE\ndenied_publish = 0\nboot = ?\n",
        "空表仍须给出计数与装配摘要占位"
    );
}

#[test]
fn health_three_numbers() {
    let env = json!({"result": {
        "modules": [
            {"name": "rr3-sima", "task": 2, "phase": "running",
             "heartbeat_ms": 200, "watchdog_ms": 1000, "since_beat_ms": 501,
             "beat_peak_ms": 640, "boot_ms": 811, "fan_dropped": 4,
             "crash_streak": 5, "restart_exhausted": true}
        ],
        "restart_exhausted": ["rr3-sima"],
        "watchdog_overruns": 3
    }});
    let out = format_health(&env).unwrap();
    let line = out.lines().nth(1).unwrap();
    for needle in [
        "rr3-sima", "running", "200", "1000", "501", "640", "811", "4", "5", "yes",
    ] {
        assert!(line.contains(needle), "健康行缺 {needle}: {line}");
    }
    for head in ["PEAK_MS", "BOOT_MS", "FAN_DROP", "CRASH", "EXHAUSTED"] {
        assert!(out.contains(head), "健康表头缺 {head}: {out}");
    }
    assert!(
        out.contains("restart_exhausted=1 watchdog_overruns=3"),
        "健康表尾必须汇总运行级终态: {out}"
    );
}

#[test]
fn health_ms_null_mark() {
    let env = json!({"result": {"modules": [{"name": "rr3-x", "boot_ms": null}]}});
    let out = format_health(&env).unwrap();
    let line = out.lines().nth(1).unwrap();
    assert!(line.ends_with('?'), "未定格的 boot_ms 应渲染 ?：{line}");
}

#[test]
fn logs_json_plumbing() {
    let env = json!({"result": {"lines": ["rrd: 监听 /tmp/a.sock", "rrd: 注册 rr3-sima task=2"]}});
    let out = format_logs(&env).unwrap();
    assert!(out.contains("rrd: 监听 /tmp/a.sock"), "{out}");
    assert!(out.contains("rrd: 注册 rr3-sima task=2"), "{out}");
    assert!(
        !out.contains("\"lines\""),
        "日志输出不得漏出 JSON 结构: {out}"
    );
    // 来源行（批1210）：这一路读的是内存环，首行必须自报口径——与 `logs --file`
    // 的落盘面是两种东西，不标来源就会被读成"日志丢了"。
    assert!(
        out.starts_with("来源：rrd 内存环"),
        "环输出首行须标来源：{out}"
    );
}

/// 欠账三格（批1212）：status 附加行必须给出计划/活/待启；缺字段时不渲染——不拿 0
/// 冒充"没有欠账"（那会把"没读到"读成"很健康"）。
#[test]
fn status_sup_counts() {
    let env = json!({"result": {
        "modules": [{"name": "rr3-a", "task": 1, "phase": "running"}],
        "sup_jobs": 1, "sup_alive": 6, "sup_due": 2
    }});
    let out = format_status(&env).unwrap();
    for want in ["sup_jobs = 1", "sup_alive = 6", "sup_due = 2"] {
        assert!(out.contains(want), "缺 {want}：{out}");
    }
    let bare = json!({"result": {"modules": []}});
    let out2 = format_status(&bare).unwrap();
    assert!(!out2.contains("sup_jobs"), "缺字段不渲染：{out2}");
}

#[test]
fn miss_as_not_null() {
    let env = json!({"result": {"modules": [{"name": "rr3-x"}]}});
    let out = format_status(&env).unwrap();
    assert!(out.contains("?"), "缺失字段应渲染 ?：{out}");
    assert!(!out.contains("null"), "缺失字段不得渲染成 null：{out}");
}

#[test]
fn malformed_not_panic() {
    assert!(format_status(&json!({})).is_err());
    assert!(format_health(&json!({"result": {}})).is_err());
    assert!(format_logs(&json!({"result": {"lines": 3}})).is_err());
    assert!(format_counters(&json!({})).is_err());
    assert!(format_counters(&json!({"result": {"counters": 3}})).is_err());
    assert!(format_reboot(&json!({"result": {}})).is_err());
    assert!(format_reboot(&json!({"result": {"reboot": false}})).is_err());
    assert!(format_wiring(&json!({})).is_err());
    assert!(
        format_wiring(&json!({"result": {"available": true}})).is_err(),
        "available:true 但缺 pins 数组 = 形状错，不得渲染空表"
    );
    assert!(format_contracts(&json!({"result": {"available": true}})).is_err());
}

#[test]
fn counters_sorted() {
    let env = json!({"result": {"counters": {
        "rr3-brain/asr_fail": 1, "rr3-brain/asr_ok": 8,
        "rr3-act/relay_on": 1, "boots": 2
    }}});
    let out = format_counters(&env).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 5, "{out}");
    assert!(lines[0].starts_with("MODULE"), "{out}");
    // 字节序：rr3-* 组在前，rrd 自有键（boots）的 rrd 组在后；组内按键名序
    assert!(
        lines[1].starts_with("rr3-act") && lines[1].contains("relay_on"),
        "{out}"
    );
    assert!(
        lines[2].starts_with("rr3-brain") && lines[2].contains("asr_fail"),
        "{out}"
    );
    assert!(
        lines[3].starts_with("rr3-brain") && lines[3].contains("asr_ok"),
        "{out}"
    );
    assert!(
        lines[4].starts_with("rrd") && lines[4].contains("boots"),
        "{out}"
    );
    assert!(out.contains(" 8"), "计数 8 应渲染: {out}");
}

#[test]
fn counters_no_counters() {
    let env = json!({"result": {"counters": {}}});
    assert_eq!(format_counters(&env).unwrap(), "（无计数）");
}

#[test]
fn counters_not_mark() {
    // 与 status 的 cell 不同：计数是 u64 全表，形状坏了报错而不是渲染 ?
    assert!(format_counters(&json!({"result": {"counters": {"boots": "x"}}})).is_err());
}

#[test]
fn reboot_acknowled() {
    let env = json!({"result": {"reboot": true}});
    let out = format_reboot(&env).unwrap();
    assert!(out.contains("重启"), "{out}");
}

/// `wiring` 渲染（续轮十五，批1166 修夹具形状）：六段齐全、判果 FAIL 显形、数组列按
/// 逗号拼接；夹具按 wire 真形状（`physical`/`hdr_pin`/`signal`/`feeds` 是数组、
/// `failsafe`/`gnd_common` 是字符串、`rated_a` 是浮点）——按显示口径写夹具正是 1164/1166
/// 两处漂移能"自证正确"的原因。
#[test]
fn wiring_fail_checks() {
    let env = json!({"result": {
        "available": true,
        "pins": [{"pin_id": "servo.pwm", "role": "servo", "instance": "main",
                  "controller": "pwm0", "channel": 0, "physical": [12, 13],
                  "direction": "out", "rail": "V5", "addr": "0x40", "device": "pwm",
                  "failsafe": "release", "mux_group": ["g0"]},
                 {"pin_id": "act.led", "role": "led", "instance": "",
                  "controller": "gpiochip0", "channel": null, "physical": [4],
                  "direction": "out", "rail": "none", "addr": "", "device": "",
                  "failsafe": "hold", "mux_group": []}],
        "domains": [{"name": "V5", "nominal_mv": 5000, "mild_mv": 4500,
                     "severe_mv": 4000, "current_cap_ma": 2000, "sense": "ina219",
                     "current_sense": "none", "switch": "none", "switchable": false,
                     "armed": false, "max_age_ms": 1000, "evidence": "measured"}],
        "wires": [{"connector": "J1", "hdr_pin": [1, 2], "signal": ["vcc", "gnd"],
                   "net": "V5", "feeds": [], "mate": "none", "keyed": true,
                   "rated_a": 2.5, "gnd_common": "none"}],
        "axis": [{"pin": "servo.pwm", "center_deg": 90, "lo_deg": 0, "hi_deg": 180,
                  "ui_at_rlo": -25, "ui_at_rhi": 25, "slew_deg_s": 120, "settle_ms": 300, "hold": "brake",
                  "current_ceil_ma": 900, "warmup_ms": 0, "hard_stop": "clamp",
                  "calibrated": false, "source": "assumption"}],
        "roles": [{"name": "servo", "slot": "act.servo", "direction": "out",
                   "requires": ["power.v5", "pwm.timer0"], "derives": []}],
        "checks": [{"item": "rail 覆盖", "pass": "pass", "reason": "ok"},
                   {"item": "电流加总", "pass": "fail", "reason": "超 2000mA"},
                   {"item": "vcc 导体", "pass": "not-applicable", "reason": "供电导体不是 pin 引用"}]
    }});
    let out = format_wiring(&env).unwrap();
    for seen in [
        "PINS（2）",
        "servo.pwm",
        "12,13",
        "release",
        "g0",
        // 可选字段的"不适用"写法：`channel: null` 与空数组都落 `-`，不许落 `?`。
        "act.led",
        "-",
        "DOMAINS（1）",
        "WIRES（1）",
        "J1",
        "1,2",
        "vcc,gnd",
        "2.5",
        "AXIS（1）",
        "ROLES（1）",
        "power.v5,pwm.timer0",
        "CHECKS（pass=1 fail=1 not-applicable=1）",
        "FAIL",
        "n/a",
        "超 2000mA",
        // 布尔统一 yes/no（批1167）：wiring 与 status/health 同一口径。
        "no",
    ] {
        assert!(out.contains(seen), "wiring 输出缺 {seen}: {out}");
    }
    assert!(!out.contains("?"), "wiring 不得有缺字段占位: {out}");
}

/// 快照未在册（`--manifest` 调试路径）：如实报不可得与原因，不造表。
#[test]
fn wiring_reason_tables() {
    let env = json!({"result": {"available": false, "reason": "未以 --profile 启动"}});
    let out = format_wiring(&env).unwrap();
    assert!(out.contains("不可得") && out.contains("--profile"), "{out}");
    assert!(!out.contains("PINS"), "不可得时不得造表: {out}");
}

/// `contracts` 渲染：四册账、真值集账与判果三段；sha256 全量可对账。
#[test]
fn contracts_set_checks() {
    let env = json!({"result": {
        "available": true,
        "contracts": [{"file": "topics.toml", "sha256": "ab12", "bytes": 321}],
        "truth_set": [{"member": "rrd", "sha256": "cd34", "bytes": 654}],
        "checks": [{"item": "齐全", "pass": "pass", "reason": "四册在册"}]
    }});
    let out = format_contracts(&env).unwrap();
    for seen in [
        "CONTRACTS（1）",
        "topics.toml",
        "ab12",
        "321",
        "TRUTH_SET（1）",
        "rrd",
        "cd34",
        "CHECKS（pass=1 fail=0 not-applicable=0）",
        "四册在册",
    ] {
        assert!(out.contains(seen), "contracts 输出缺 {seen}: {out}");
    }
}

#[test]
fn cfg_tristate_rows() {
    let env = json!({"result": {
        "available": true,
        "profile": "esp32-mini",
        "count": 2,
        "drift": 1,
        "entries": [
            {"target": "domain", "name": "rail5v", "key": "armed",
             "saved": false, "active": false, "pending": false, "in_sync": true},
            {"target": "axis", "name": "pan", "key": "current_ceil_ma",
             "saved": 750, "active": 700, "pending": 750, "in_sync": false}
        ]
    }});
    let out = format_cfg(&env).unwrap();
    for seen in ["TARGET", "rail5v", "no", "pan", "750", "700", "漂移=1"] {
        assert!(out.contains(seen), "cfg 输出缺 {seen}: {out}");
    }
    let unavail = json!({"result": {"available": false, "reason": "快照未在册"}});
    assert!(format_cfg(&unavail).unwrap().contains("不可得：快照未在册"));
    assert!(format_cfg(&json!({"result": {"available": true}})).is_err());
}

/// cfg 渲染要求 result.drift 为整数（缺件/错型点名拒）。
#[test]
fn cfg_requires_drift() {
    let ok = json!({"result": {"available": true, "entries": [], "profile": "p", "drift": 2}});
    assert!(format_cfg(&ok).unwrap().contains("漂移=2"));
    let missing = json!({"result": {"available": true, "entries": [], "profile": "p"}});
    assert!(format_cfg(&missing).unwrap_err().contains("result.drift"));
    let wrong = json!({"result": {"available": true, "entries": [], "profile": "p", "drift": "2"}});
    assert!(format_cfg(&wrong).unwrap_err().contains("result.drift"));
}

/// 单元格数字口径：无符号与负值都原样（`ui_at_rlo = -25` 不得渲染成 `?`），
/// 缺字段/浮点/字符串仍显式 `?`。
#[test]
fn cell_signed_numbers() {
    let v = json!({"pos": 5, "neg": -1, "big": 9_007_199_254_740_993u64, "f": -1.5, "s": "x"});
    assert_eq!(cell(&v, "pos"), "5");
    assert_eq!(cell(&v, "neg"), "-1");
    assert_eq!(cell(&v, "big"), "9007199254740993");
    assert_eq!(cell(&v, "f"), "?");
    assert_eq!(cell(&v, "s"), "x");
    assert_eq!(cell(&v, "absent"), "?");
}
