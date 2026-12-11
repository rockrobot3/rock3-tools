// SPDX-License-Identifier: Apache-2.0
//! 稳态段用例（批903 自 `tests.rs` 拆出）：稳态一拍聚合的峰值/心跳/看门狗/
//! 拒心跳读数与尾行渲染。夹具 `steady_row`/`steady_tail_ok` 随用例同册，
//! 链形状/取证/启动段用例留父册，判据不变。

use super::*;

/// 稳态段四模块齐备的一拍（相位/数值可被测试覆写）。
fn steady_row(name: &str, phase: &str, hb: u64, wd: u64, since: u64) -> String {
    format!("{name}  2  {phase}  {hb}  {wd}  {since}\n")
}

#[test]
fn steady_peak_observer() {
    let mut agg = Rr3SteadyAgg::default();
    agg.rr3_steady_feed(&format!(
        "NAME  TASK  PHASE  HB_MS  WD_MS  SINCE_BEAT_MS\n{}{}",
        steady_row("rr3-sense", "running", 200, 1000, 120),
        steady_row("rr3-obs", "running", 500, 1500, 900),
    ))
    .unwrap();
    agg.rr3_steady_feed(&steady_row("rr3-sense", "running", 200, 1000, 340))
        .unwrap();
    let e = agg.mods.get("rr3-sense").unwrap();
    assert_eq!(e.max_since_ms, 340, "峰值取两拍最大");
    assert_eq!(agg.samples, 2);
    assert!(!agg.mods.contains_key("rr3-obs"), "观察者不计入稳态判据");
}

#[test]
fn steady_feed_footer() {
    let mut agg = Rr3SteadyAgg::default();
    agg.rr3_steady_feed(&format!(
        "NAME  TASK  PHASE  HB_MS  WD_MS  SINCE_BEAT_MS\n{}restart_exhausted=0 watchdog_overruns=0\n",
        steady_row("rr3-sense", "running", 200, 1000, 120),
    ))
    .unwrap();
    assert_eq!(agg.samples, 1);
    assert!(agg.mods.contains_key("rr3-sense"));
}

/// 收尾 status 的健康读数（三个受判单调计数为 0；拒心跳只入报告，批768）。
fn steady_tail_ok(agg: &mut Rr3SteadyAgg) {
    agg.rr3_steady_tail(
        "fan_dropped = 0\nfan_write_timeout = 0\nlog_write = max_us=120 slow=0\nbeat_rejected = 0\n",
    )
    .unwrap();
}

#[test]
fn steady_rej_watchdog() {
    let mut four = String::new();
    for m in RR3_STEADY_MODS {
        four.push_str(&steady_row(m, "running", 200, 1000, 80));
    }
    let mut ok = Rr3SteadyAgg::default();
    ok.rr3_steady_feed(&four).unwrap();
    steady_tail_ok(&mut ok);
    ok.rr3_steady_check().unwrap();

    let mut short = Rr3SteadyAgg::default();
    short
        .rr3_steady_feed(&steady_row(RR3_SIM_MODULE_A, "running", 200, 1000, 80))
        .unwrap();
    assert!(short.rr3_steady_check().unwrap_err().contains("缺模块"));

    let mut down = Rr3SteadyAgg::default();
    down.rr3_steady_feed(&four.replace("running", "starting"))
        .unwrap();
    assert!(down.rr3_steady_check().unwrap_err().contains("running"));

    let mut slow = Rr3SteadyAgg::default();
    slow.rr3_steady_feed(&four.replace("  80\n", "  1200\n"))
        .unwrap();
    assert!(slow.rr3_steady_check().unwrap_err().contains("看门狗"));
}

#[test]
fn steady_zero_peak() {
    let mut four = String::new();
    for m in RR3_STEADY_MODS {
        four.push_str(&steady_row(m, "running", 200, 1000, 80));
    }
    let mut agg = Rr3SteadyAgg::default();
    agg.rr3_steady_feed(&four).unwrap();
    assert!(
        agg.rr3_steady_check().unwrap_err().contains("未采到"),
        "没采到阻塞面读数必须不通过（不拿 0 冒充）"
    );
    agg.rr3_steady_tail("fan_dropped = 3\nfan_write_timeout = 2\nlog_write = max_us=900 slow=1\n")
        .unwrap();
    assert_eq!(agg.log_max_us, Some(900), "落盘峰值原样入报告");
    let e = agg.rr3_steady_check().unwrap_err();
    assert!(e.contains("fan_dropped=3"), "{e}");
    assert!(e.contains("fan_write_timeout=2"), "{e}");
    assert!(e.contains("log_sink_slow=1"), "{e}");
    agg.rr3_steady_tail(
        "fan_dropped = 0\nfan_write_timeout = 0\nlog_write = max_us=120 slow=0\nbeat_rejected = 0\n",
    )
    .unwrap();
    agg.rr3_steady_check().unwrap();
    let s = agg.rr3_steady_summary();
    for needle in [
        "since_max=80",
        "wd_min=1000",
        "fd=0",
        "wr=0",
        "slow=0",
        "log_max_us=120",
        "br=0",
        "boot_max=?",
    ] {
        assert!(s.contains(needle), "摘要缺 {needle}: {s}");
    }
}

/// 拒心跳读数只入报告、不设门（批768）：非零不判失败，缺行渲染 `?`——先把健康
/// 基线采出来，有基线后再决定是否进零判据（与 `fan_dropped` 的分档节奏一致）。
#[test]
fn steady_beat_rej_readout() {
    let mut four = String::new();
    for m in RR3_STEADY_MODS {
        four.push_str(&steady_row(m, "running", 200, 1000, 80));
    }
    let mut agg = Rr3SteadyAgg::default();
    agg.rr3_steady_feed(&four).unwrap();
    agg.rr3_steady_tail(
        "fan_dropped = 0\nfan_write_timeout = 0\nlog_write = max_us=120 slow=0\nbeat_rejected = 2\n",
    )
    .unwrap();
    agg.rr3_steady_check().unwrap();
    assert!(
        agg.rr3_steady_text(60_000).contains("beat_rejected=2"),
        "报告须带拒心跳读数: {}",
        agg.rr3_steady_text(60_000)
    );
    agg.rr3_steady_tail("fan_dropped = 0\nfan_write_timeout = 0\nlog_write = max_us=120 slow=0\n")
        .unwrap();
    assert!(
        agg.rr3_steady_text(60_000).contains("beat_rejected=?"),
        "缺行渲染 ?（不拿 0 冒充）: {}",
        agg.rr3_steady_text(60_000)
    );
}

#[test]
fn steady_tail_fan_line() {
    let mut agg = Rr3SteadyAgg::default();
    let e = agg
        .rr3_steady_tail("fan_write_timeout = 0\nlog_write = max_us=120 slow=0\n")
        .unwrap_err();
    assert!(e.contains("fan_dropped"), "缺行必须点名: {e}");
}

#[test]
fn steady_names_module() {
    let mut four = String::new();
    for m in RR3_STEADY_MODS {
        let row = if m == "rr3-sense" {
            format!("{m}  2  running  200  1000  80  0  ?  2\n")
        } else {
            steady_row(m, "running", 200, 1000, 80)
        };
        four.push_str(&row);
    }
    let mut agg = Rr3SteadyAgg::default();
    agg.rr3_steady_feed(&four).unwrap();
    steady_tail_ok(&mut agg);
    let e = agg.rr3_steady_check().unwrap_err();
    assert!(e.contains("模块级丢帧"), "{e}");
    assert!(e.contains("rr3-sense=2"), "丢帧必须点名到模块: {e}");
}

#[test]
fn steady_peak_column() {
    let mut agg = Rr3SteadyAgg::default();
    agg.rr3_steady_feed("rr3-act  2  running  200  1000  150  260  ?  0\n")
        .unwrap();
    assert_eq!(agg.mods["rr3-act"].max_peak_ms, 260, "第七列是续命峰值");
    assert_eq!(agg.mods["rr3-act"].max_since_ms, 150);
    assert_eq!(agg.mods["rr3-act"].boot_ms, None, "boot 的 ? 不得当 0");
    assert!(
        agg.rr3_steady_summary().contains("boot_max=?"),
        "未定格如实渲染 ?"
    );
    let mut b = Rr3SteadyAgg::default();
    b.rr3_steady_feed("rr3-act  2  running  200  1000  150  260  55  0\n")
        .unwrap();
    assert!(
        b.rr3_steady_summary().contains("boot_max=55"),
        "冷启动基线取各模块最大"
    );
}

#[test]
fn steady_bad_numeric() {
    let mut agg = Rr3SteadyAgg::default();
    assert!(agg.rr3_steady_feed("NAME  TASK\n").is_err(), "打空必须报错");
    assert!(
        agg.rr3_steady_feed("rr3-sense  2  running  200  1000  ?\n")
            .unwrap_err()
            .contains("非数字"),
        "缺失数字不得静默当 0"
    );
}
