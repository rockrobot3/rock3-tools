// SPDX-License-Identifier: Apache-2.0
//! httpd 纯逻辑层单测（自同名单测模块原样抽出，判据不变）。

use super::*;

/// P1-3 / N-30 令牌校验：body 取 token、恒时比较、5 次/60s 短锁。
#[test]
fn admin_token_check() {
    assert!(rr3_ct_eq(RR3_BOARD_ADMIN_TOKEN, RR3_BOARD_ADMIN_TOKEN));
    assert!(!rr3_ct_eq(RR3_BOARD_ADMIN_TOKEN, "wrong"));
    assert!(!rr3_ct_eq("secret", "secr"), "前缀截断应拒");
    assert!(!rr3_ct_eq("secret", "secretX"), "超长应拒");
    assert_eq!(
        rr3_body_token(format!("{{\"token\":\"{}\"}}", RR3_BOARD_ADMIN_TOKEN).as_bytes())
            .as_deref(),
        Some(RR3_BOARD_ADMIN_TOKEN)
    );
    assert!(rr3_body_token(b"{}").is_none(), "缺 token 应拒");
    assert!(rr3_body_token(b"not json").is_none(), "坏 JSON 应拒");
    assert!(
        rr3_body_token(br#"{"token":123}"#).is_none(),
        "非串 token 应拒"
    );
    let mut lim = Rr3AuthLimiter::new();
    for _ in 0..(RR3_AUTH_FAIL_MAX - 1) {
        assert_eq!(lim.rr3_check(false, 100), Rr3AuthRes::Deny);
    }
    assert_eq!(
        lim.rr3_check(false, 100),
        Rr3AuthRes::Locked,
        "错令牌达 {RR3_AUTH_FAIL_MAX} 次即锁定"
    );
    assert_eq!(
        lim.rr3_check(false, 100),
        Rr3AuthRes::Locked,
        "锁定期间继续 429"
    );
    assert_eq!(
        lim.rr3_check(true, 100),
        Rr3AuthRes::Locked,
        "锁定期间正确令牌同样 429（不绕过锁定）"
    );
    assert_eq!(
        lim.rr3_check(true, 100 + RR3_AUTH_WIN_SECS),
        Rr3AuthRes::Ok,
        "窗口过期后正确令牌放行并清零"
    );
    assert_eq!(
        lim.rr3_check(false, 100 + RR3_AUTH_WIN_SECS),
        Rr3AuthRes::Deny,
        "清零后重新计数"
    );
    for _ in 0..RR3_AUTH_FAIL_MAX {
        lim.rr3_check(false, 200);
    }
    assert_eq!(lim.rr3_check(false, 200), Rr3AuthRes::Locked);
    assert_eq!(
        lim.rr3_check(false, 200 + RR3_AUTH_WIN_SECS),
        Rr3AuthRes::Deny,
        "窗口过期解锁并重新计数"
    );
}

/// 表即分派真值：表内每行可查、method/path 交叉必拒（防"GET 走写口"的
/// 白名单越界——W4-2 起第五列处理臂就是分派本身，结构上无表臂漂移）。
#[test]
fn route_table_truth() {
    for (method, path, _, _, _) in RR3_BOARD_ROUTES {
        assert!(
            rr3_route_lookup(method, path).is_some(),
            "表内行查不到: {method} {path}"
        );
    }
    assert!(rr3_route_lookup("GET", "/api/board/nope").is_none());
    assert!(
        rr3_route_lookup("POST", "/api/board/state").is_none(),
        "读端点不受 POST——写口白名单外 fail-closed"
    );
    assert!(
        rr3_route_lookup("GET", "/api/board/wifi").is_none(),
        "写端点不受 GET"
    );
    assert!(rr3_route_lookup("PUT", "/api/board/wifi").is_none());
    assert!(rr3_route_lookup("GET", "/api/brain/ops").is_none());
    assert!(rr3_route_lookup("GET", "/api/board/state/extra").is_none());
}

/// covers 形制（同 check.sh ⑩ 扫描执法语义）：带斜杠且不以 `/` 开头；
/// applies 只收 `live`/空；method 词表只收 GET/POST（注册面映射与 handler
/// 识别共用同一词表——批N14 件二扩 POST 行时钉死）。
#[test]
fn covers_shape() {
    for (method, path, covers, applies, _) in RR3_BOARD_ROUTES {
        assert!(
            *method == "GET" || *method == "POST",
            "method 词表外: {path} {method}"
        );
        assert!(!path.is_empty(), "空 path 行");
        assert!(
            applies.is_empty() || *applies == "live",
            "applies 形制乱写: {path} {applies}"
        );
        for c in *covers {
            assert!(
                c.contains('/') && !c.starts_with('/'),
                "covers 形制乱写: {path} {c}（应为 <路>/<字段>）"
            );
        }
    }
}

/// R4-e 板载页契约：外链脚本样式 + 令牌登录换会话/CSRF；无令牌头轮询/无逐字符
/// 请求/无永久轮询/无 localStorage；状态单请求退避在脚本内。
#[test]
fn board_page_contract() {
    let html = RR3_BOARD_INDEX_HTML;
    let js = RR3_BOARD_APP_JS;
    for need in [
        "/app.js",
        "/app.css",
        "id=\"login-form\"",
        "id=\"login-token\"",
        "id=\"confirm\"",
    ] {
        assert!(html.contains(need), "板载页缺 {need}");
    }
    for need in [
        "X-RR3-CSRF",
        "/api/board/auth/login",
        "/api/board/auth/status",
        "/api/board/auth/logout",
        "/api/board/audit",
        "/api/board/state",
        "boardBackoffNext",
        "boardInFlight",
        "boardStateOnce",
        "boardAuditLoad",
    ] {
        assert!(js.contains(need), "板载脚本缺 {need}");
    }
    for bad in ["X-RR3-Token", "localStorage", "oninput", "setInterval"] {
        assert!(
            !html.contains(bad) && !js.contains(bad),
            "板载页残留禁用面 {bad}"
        );
    }
    assert!(
        html.contains("该板型不支持") || js.contains("该板型不支持"),
        "不支持能力须如实点名"
    );
}

/// 配网页字段名与写口解析器同源（`pass` 字段）。
#[test]
fn index_pass_field() {
    assert!(
        RR3_BOARD_APP_JS.contains("{ ssid, pass }"),
        "配网页必须发 `pass` 字段（写口 rr3_wifi_write_body 只认 pass）"
    );
    assert!(
        !RR3_BOARD_APP_JS.contains("password:"),
        "配网页不得发 `password`（会被写口判 body 解析失败）"
    );
}

/// OLED 写口：全屏中英文 ≤64 字/192B + status 模式；空/控制字符/超长拒。
#[test]
fn oled_body_text_hold() {
    let w = rr3_oled_body(br#"{"text":"LEFT 1/10","hold":true}"#).unwrap();
    assert_eq!(w.text, "LEFT 1/10");
    assert!(!w.status);
    assert!(w.hold, "hold=true 应保持提示不被表情覆盖");
    let w = rr3_oled_body(br#"{"text":"LEFT 1/10"}"#).unwrap();
    assert!(!w.hold, "hold 缺席＝不保持");
    let w = rr3_oled_body("{\"text\":\"你好洛克\n第二行\"}".as_bytes()).unwrap();
    assert!(w.text.contains("你好洛克"));
    let s = rr3_oled_body(br#"{"mode":"status"}"#).unwrap();
    assert!(s.status);
    let c = rr3_oled_body(br#"{"mode":"cancel"}"#).unwrap();
    assert!(c.cancel && !c.status && !c.hold);
    assert!(rr3_oled_body(br#"{"text":""}"#).is_err());
    assert!(rr3_oled_body(b"{}").is_err());
    assert!(rr3_oled_body(b"not json").is_err());
    assert!(rr3_oled_body(br#"{"text":"x","hold":1}"#).is_err());
    assert!(rr3_oled_body(br#"{"mode":"frame"}"#).is_err());
    assert!(rr3_oled_body(br#"{"text":"a\u0007b"}"#).is_err());
    let long = format!("{{\"text\":\"{}\"}}", "A".repeat(65));
    assert!(rr3_oled_body(long.as_bytes()).is_err());
    let wide = format!("{{\"text\":\"{}\"}}", "汉".repeat(65));
    assert!(rr3_oled_body(wide.as_bytes()).is_err());
}

/// 表情写口：白名单闭门 + hold_ms 上界。
#[test]
fn face_body_whitelist() {
    let w = rr3_face_body(br#"{"expression":"happy","hold_ms":2500}"#).unwrap();
    assert_eq!(w.expression, "happy");
    assert_eq!(w.hold_ms, 2500);
    let w = rr3_face_body(br#"{"expression":"idle"}"#).unwrap();
    assert_eq!(w.hold_ms, 2500, "缺省 2.5s 自动回落");
    let w = rr3_face_body(br#"{"expression":"idle","hold_ms":0}"#).unwrap();
    assert_eq!(w.hold_ms, 0, "显式 0＝保持");
    assert!(rr3_face_body(br#"{"expression":"bogus"}"#).is_err());
    assert!(rr3_face_body(b"{}").is_err());
    assert!(rr3_face_body(br#"{"expression":"happy","hold_ms":60001}"#).is_err());
}

/// 舵机写口：逻辑有限行程（pan 60..120 中位 90；tilt -25..25，0=垂直、负抬头正低头）。
#[test]
fn servo_body_range() {
    let w = rr3_servo_body(br#"{"pan":90,"tilt":0}"#).unwrap();
    assert_eq!((w.pan, w.tilt), (Some(90), Some(0)));
    assert_eq!((w.pan_raw, w.tilt_raw), (Some(114), Some(115)));
    let w = rr3_servo_body(br#"{"tilt":-25}"#).unwrap();
    assert_eq!((w.pan, w.tilt), (None, Some(-25)));
    assert_eq!(w.tilt_raw, Some(90));
    let w = rr3_servo_body(br#"{"tilt":25}"#).unwrap();
    assert_eq!((w.pan, w.tilt), (None, Some(25)));
    assert_eq!(w.tilt_raw, Some(140));
    assert!(rr3_servo_body(br#"{"pan":59}"#).is_err());
    assert!(rr3_servo_body(br#"{"pan":121}"#).is_err());
    assert!(rr3_servo_body(br#"{"tilt":-26}"#).is_err());
    assert!(rr3_servo_body(br#"{"tilt":26}"#).is_err());
    assert!(rr3_servo_body(b"{}").is_err());
    assert!(rr3_servo_body(b"not json").is_err());
}

/// 写口 body 解析域（纯函数）：合法/空密码合法（开放网络）/坏 JSON/缺字段/
/// 非串字段全点名。
#[test]
fn wifi_body_domain() {
    let (s, p) = rr3_wifi_write_body(br#"{"ssid":"ap","pass":"pw"}"#).unwrap();
    assert_eq!((s.as_str(), p.as_str()), ("ap", "pw"));
    assert!(
        rr3_wifi_write_body(br#"{"ssid":"ap","pass":""}"#).is_ok(),
        "空密码合法（开放网络）"
    );
    assert!(rr3_wifi_write_body(b"not json").is_err(), "坏 JSON 必须红");
    assert!(
        rr3_wifi_write_body(br#"{"ssid":"ap"}"#).is_err(),
        "pass 缺席必须红"
    );
    assert!(
        rr3_wifi_write_body(br#"{"pass":"pw"}"#).is_err(),
        "ssid 缺席必须红"
    );
    assert!(
        rr3_wifi_write_body(br#"{"ssid":1,"pass":"pw"}"#).is_err(),
        "非串字段必须红"
    );
}

/// 写口应答 JSON 形状：四字段名/类型钉死（拒绝态与成功态同形状——
/// 宿主消费面契约面）。
#[test]
fn wifi_json_shape() {
    let mk = |r: &Rr3WifiWriteResult| {
        let v: serde_json::Value = serde_json::from_str(&rr3_wifi_write_json(r)).unwrap();
        v
    };
    let v = mk(&Rr3WifiWriteResult {
        ok: true,
        connected: true,
        reverted: false,
        stage: "apply",
    });
    assert_eq!(v["ok"], true);
    assert_eq!(v["connected"], true);
    assert_eq!(v["reverted"], false);
    assert_eq!(v["stage"], "apply");
    assert_eq!(v.as_object().unwrap().len(), 4);
    let v = mk(&Rr3WifiWriteResult::rejected("form"));
    assert_eq!(v["ok"], false);
    assert_eq!(v["connected"], false);
    assert_eq!(v["reverted"], false);
    assert_eq!(v["stage"], "form");
    assert_eq!(v.as_object().unwrap().len(), 4);
}

/// state JSON 形状：字段名/类型钉死（宿主消费面契约面）。
#[test]
fn state_json_shape() {
    let s = Rr3BoardStateSnapshot {
        pan_deg: 90,
        tilt_deg: 0,
        pan_pwm_us: 1500,
        tilt_pwm_us: 1511,
        frame_mode: false,
        expr_mode: true,
        status_mode: false,
        expression: "idle".into(),
        pan_lo: 60,
        pan_hi: 120,
        pan_center: 90,
        tilt_lo: -25,
        tilt_hi: 25,
        tilt_center: 0,
        wander_on: false,
        rail_mv: 5123,
        rail_raw: 2048,
        rail_valid: true,
        rail_tier: "Ok",
        rail_low_events: 0,
        move_fail_events: 2,
        selfheal_skipped: 0,
        binding_mismatch: 1,
        audio_on: true,
        audio_seq: 7,
        audio_sent: 100,
        audio_dropped: 3,
        tts_gate: false,
        tts_played: 5,
        tts_fail: 1,
        say_done: 3,
        say_ok: 2,
        rounds_replied: 0,
        rounds_audible: 0,
        mech_cancel: 0,
        mech_timeout: 0,
        barge_in_detected: 0,
    };
    let v: serde_json::Value = serde_json::from_str(&rr3_state_json(&s)).unwrap();
    assert_eq!(v["pan_deg"], 90);
    assert_eq!(v["rail_tier"], "Ok");
    assert_eq!(v["rail_valid"], true);
    assert_eq!(v["move_fail_events"], 2);
    assert_eq!(v["binding_mismatch"], 1);
    assert_eq!(v["audio_sent"], 100);
    assert_eq!(v["expr_mode"], true);
    assert_eq!(v["tts_played"], 5);
    assert_eq!(v["tts_fail"], 1);
    assert_eq!(v["say_done"], 3);
    assert_eq!(v["say_ok"], 2);
    assert!(v["capabilities"]["voice_local"].is_boolean());
    assert_eq!(v["expression"], "idle");
    assert_eq!(v["pan_pwm_us"], 1500);
    assert_eq!(v["tilt_pwm_us"], 1511);
    assert_eq!(v["pan_min"], 60);
    assert_eq!(v["pan_max"], 120);
    assert_eq!(v["pan_center"], 90);
    assert_eq!(v["tilt_min"], -25);
    assert_eq!(v["tilt_max"], 25);
    assert_eq!(v["tilt_center"], 0);
    assert_eq!(v["tilt_deg"], 0);
    assert_eq!(v.as_object().unwrap().len(), 34);
    assert_eq!(v[rr_dialog_mech::CNT_ROUNDS_REPLIED], 0);
}

/// bindings JSON 形状：未注入整体 null；注入态十一键全名＋None→null；GPIO
/// 十键数字值、cred_store 字符串值（批N17 件四——键名与 rr-ipc 在册表同源）。
#[test]
fn bindings_json_shape() {
    assert_eq!(rr3_bindings_json(None), "null");
    let b = Rr3BoardBindings {
        i2c_sda: Some(21),
        i2c_scl: Some(22),
        adc_rail_pin: Some(34),
        uart2_tx: Some(18),
        uart2_rx: Some(19),
        ledc_pan: Some(32),
        ledc_tilt: Some(33),
        i2s_bclk: Some(4),
        i2s_sd: Some(27),
        i2s_ws: None,
        cred_store: Some("nvs:rr3".into()),
    };
    let v: serde_json::Value = serde_json::from_str(&rr3_bindings_json(Some(&b))).unwrap();
    assert_eq!(v["i2c_sda"], 21);
    assert_eq!(v["i2s_ws"], serde_json::Value::Null);
    assert_eq!(v["cred_store"], "nvs:rr3", "cred_store 字符串值（非 GPIO）");
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "adc_rail_pin",
            "cred_store",
            "i2c_scl",
            "i2c_sda",
            "i2s_bclk",
            "i2s_sd",
            "i2s_ws",
            "ledc_pan",
            "ledc_tilt",
            "uart2_rx",
            "uart2_tx",
        ],
        "恰十一键（rr-ipc 在册表封闭域）"
    );
    assert_eq!(v.as_object().unwrap().len(), 11);
}
