// SPDX-License-Identifier: Apache-2.0
//! 自治健康门查询（0.0.8 R3-b）：OTA 确认门复用的服务/音频就绪判据。

use std::sync::atomic::Ordering;

use rr_autonomy::Rr3TaskState;

use super::{Rr3Task, SNAP, SUP_ON, WIRED};

/// 服务面就绪（监督在跑且已接线任务全部 Running）。
pub(crate) fn rr3_health_ready() -> Result<(), &'static str> {
    if !SUP_ON.load(Ordering::Acquire) {
        return Err("services");
    }
    let g = SNAP.lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = g.as_ref() else {
        return Err("services");
    };
    for task in WIRED {
        if h.state[task.index()] != Rr3TaskState::Running {
            return Err("services");
        }
    }
    Ok(())
}

/// 音频面就绪（audio-in 与 audio-out 均 Running）。
pub(crate) fn rr3_audio_ready() -> Result<(), &'static str> {
    let g = SNAP.lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = g.as_ref() else {
        return Err("audio");
    };
    for task in [Rr3Task::AudioIn, Rr3Task::AudioOut] {
        if h.state[task.index()] != Rr3TaskState::Running {
            return Err("audio");
        }
    }
    Ok(())
}
