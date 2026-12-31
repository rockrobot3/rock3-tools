// SPDX-License-Identifier: Apache-2.0
//! 参数裁决面：旗标组合与取值域（互斥/归属/白名单/fail-closed ①②）。
//! 纯判据、零进程零 IO；解析编排留在父文件 `drill.rs`。

use super::Rr3SimArgs;

/// 旗标组合与取值域裁决（互斥/归属/白名单/fail-closed ① ②），parse 只编排。
pub(super) fn rr3_sim_args_check(a: &Rr3SimArgs) -> Result<(), String> {
    rr3_args_modes(a)?;
    rr3_args_hold(a)?;
    rr3_args_audio(a)?;
    rr3_args_cloud(a)
}

/// `--hold-ms`：仅 --chain 适用；1s 起、10min 封顶（短于此无稳态判据意义）。
fn rr3_args_hold(a: &Rr3SimArgs) -> Result<(), String> {
    let Some(ms) = a.hold_ms else {
        return Ok(());
    };
    if !a.chain {
        return Err("--hold-ms 仅 --chain 演练适用".to_string());
    }
    if !(1000..=600_000).contains(&ms) {
        return Err(format!(
            "--hold-ms 须在 1000..600000 之间（当前 {ms}）：稳态段少于 1s 无判据意义"
        ));
    }
    Ok(())
}

/// 三种演练模式互斥（各证一面，不合并）。
fn rr3_args_modes(a: &Rr3SimArgs) -> Result<(), String> {
    rr3_modes_chain(a)?;
    rr3_modes_brain(a)
}

/// --chain 与 --brain/--profile 互斥（全链闭环与后两者各证一面）。
fn rr3_modes_chain(a: &Rr3SimArgs) -> Result<(), String> {
    if (a.brain || a.profile.is_some()) && a.chain {
        return Err(
            "--chain 与 --brain/--profile 同给：全链闭环、对话闭环与装配演练互斥（各证一面，不合并）"
                .to_string(),
        );
    }
    Ok(())
}

/// --brain 与 --profile 互斥（对话闭环演练与装配演练各证一面）。
fn rr3_modes_brain(a: &Rr3SimArgs) -> Result<(), String> {
    if a.brain && a.profile.is_some() {
        return Err(
            "--brain 与 --profile 同给：对话闭环演练与装配演练互斥（各证一面，不合并）".to_string(),
        );
    }
    Ok(())
}

/// 音频双后端旗标：仅 --brain 适用，白名单 + 板面约束（fail-closed ①②）。
fn rr3_args_audio(a: &Rr3SimArgs) -> Result<(), String> {
    rr3_audio_backend(a, "--audio-backend", a.audio_backend.as_ref())?;
    rr3_audio_backend(a, "--sink-backend", a.sink_backend.as_ref())?;
    rr3_audio_pairs(a)
}

/// 单面后端旗标的归属与白名单（`--audio-backend` / `--sink-backend` 同域）。
fn rr3_audio_backend(a: &Rr3SimArgs, flag: &str, backend: Option<&String>) -> Result<(), String> {
    let Some(b) = backend else {
        return Ok(());
    };
    if !a.brain {
        return Err(format!("{flag} 仅 --brain 演练适用"));
    }
    rr3_backend_known(flag, b)
}

/// 后端词必须在白名单（与 RR3_HAL_BACKEND 同表）。
fn rr3_backend_known(flag: &str, b: &str) -> Result<(), String> {
    const AUDIO_BACKENDS: [&str; 5] = ["sim", "linux", "esp32", "mac", "placeholder"];
    if !AUDIO_BACKENDS.contains(&b) {
        return Err(format!(
            "{flag} 取值不认: {b}（允许 sim/linux/esp32/mac/placeholder——与 RR3_HAL_BACKEND 同白名单）"
        ));
    }
    Ok(())
}

/// 两后端组合裁决（fail-closed ①②）。
fn rr3_audio_pairs(a: &Rr3SimArgs) -> Result<(), String> {
    rr3_audio_sink_ok(a)?;
    rr3_audio_src_ok(a)
}

/// fail-closed ②（A 批 c4）：板无扬声器，回放恒宿主——显式给 esp32 即拒。
fn rr3_audio_sink_ok(a: &Rr3SimArgs) -> Result<(), String> {
    if a.sink_backend.as_deref() == Some("esp32") {
        return Err(
            "--sink-backend esp32 拒收：板无扬声器，TTS 回放恒宿主（mac AudioQueue / sim 尾窗）"
                .to_string(),
        );
    }
    Ok(())
}

/// fail-closed ①（A 批 c4）：esp32 源未显式给回放后端拒起——缺省跟随
/// audio_backend 会令 interact 吃 esp32 抢同一 UART（Rr3UartConn flock 跨进程
/// 排他），探活必败；板面流与回放是两块后端，必须分列明示。
fn rr3_audio_src_ok(a: &Rr3SimArgs) -> Result<(), String> {
    if a.audio_backend.as_deref() == Some("esp32") && a.sink_backend.is_none() {
        return Err(
            "--audio-backend esp32 必须显式给 --sink-backend（板面流与回放是两块后端；缺省跟随会令 interact 抢同一 UART 被 flock 拒）"
                .to_string(),
        );
    }
    Ok(())
}

/// 云端旗标：仅 --brain 适用，枚举 + 端点形状 + real 必须显式端点。
fn rr3_args_cloud(a: &Rr3SimArgs) -> Result<(), String> {
    rr3_cloud_mode(a)?;
    rr3_cloud_url(a)?;
    rr3_cloud_real(a)
}

/// real 必须显式端点（演练 config 缺省是死地址，fail-closed 不落）。
fn rr3_cloud_real(a: &Rr3SimArgs) -> Result<(), String> {
    if a.brain_cloud.as_deref() == Some("real") && a.brain_base_url.is_none() {
        return Err(
            "--brain-cloud real 必须显式给 --brain-base-url（演练 config 缺省是死地址，fail-closed 不落）"
                .to_string(),
        );
    }
    Ok(())
}

/// 云模式枚举与 --brain 归属。
fn rr3_cloud_mode(a: &Rr3SimArgs) -> Result<(), String> {
    let Some(c) = &a.brain_cloud else {
        return Ok(());
    };
    if !a.brain {
        return Err("--brain-cloud 仅 --brain 演练适用".to_string());
    }
    rr3_cloud_known(c)
}

/// 云模式词必须在白名单（mock/real）。
fn rr3_cloud_known(c: &str) -> Result<(), String> {
    const BRAIN_CLOUDS: [&str; 2] = ["mock", "real"];
    if !BRAIN_CLOUDS.contains(&c) {
        return Err(format!("--brain-cloud 取值不认: {c}（允许 mock/real）"));
    }
    Ok(())
}

/// 云端点形状与 mock/real 组合。
fn rr3_cloud_url(a: &Rr3SimArgs) -> Result<(), String> {
    let Some(u) = &a.brain_base_url else {
        return Ok(());
    };
    if !a.brain {
        return Err("--brain-base-url 仅 --brain 演练适用".to_string());
    }
    rr3_cloud_url_ok(a, u)
}

/// mock/real 组合门 + 端点形状门。
fn rr3_cloud_url_ok(a: &Rr3SimArgs, u: &str) -> Result<(), String> {
    if a.brain_cloud.as_deref() != Some("real") {
        return Err(
            "--brain-base-url 仅 --brain-cloud real 适用：mock 云不碰网络，端点给了也不会被读"
                .to_string(),
        );
    }
    if !rr3_url_http_ok(u) {
        return Err(format!(
            "--brain-base-url 须是合法 http(s):// 地址（不得含空白/引号/反斜杠/控制字符）: {u}"
        ));
    }
    Ok(())
}

/// 端点须是 http(s) 绝对地址，且不得含会破坏 TOML 配置的字符。
fn rr3_url_http_ok(u: &str) -> bool {
    let rest = u
        .strip_prefix("http://")
        .or_else(|| u.strip_prefix("https://"));
    let bad = u.bytes().any(|b| {
        [
            b.is_ascii_control(),
            b.is_ascii_whitespace(),
            b == b'"',
            b == b'\\',
        ]
        .iter()
        .any(|x| *x)
    });
    let checks = [matches!(rest, Some(r) if !r.is_empty()), !bad];
    checks.iter().all(|ok| *ok)
}
