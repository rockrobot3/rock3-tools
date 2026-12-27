// SPDX-License-Identifier: Apache-2.0
//! PWM sysfs 端口（批900 自 `ports.rs` 按职责拆出）：`root/pwm{0,1}` 两通道，
//! 首写 export + period 配置，事务级只写 duty/enable；根可注入供单测用临时树。
//! 其余四端口（UART/I2C/ADC/Clock）留在父模块。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rr_periph_proto::ports::{Rr3PwmChannel, Rr3PwmPort};

use crate::board::{env_str, pwm_ticks_to_ns, ENV_PWM_ROOT, PWM_CHANNELS, PWM_PERIOD_NS, PWM_ROOT};

use super::{read_u64, write_u64};

/// sysfs PWM 端口：`root/pwm{0,1}` 两个通道；首次写即 export + period 配置。
pub struct PwmPort {
    root: PathBuf,
    ensured: [bool; 2],
}

impl PwmPort {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            ensured: [false; 2],
        }
    }

    pub fn default_root() -> Self {
        Self::new(env_str(ENV_PWM_ROOT, PWM_ROOT))
    }

    fn ensure(&mut self, idx: usize) -> Result<(), String> {
        if self.ensured[idx] {
            return Ok(());
        }
        let dir = self.root.join(PWM_CHANNELS[idx]);
        if !dir.exists() {
            self.ensure_export(idx, &dir)?;
        }
        self.ensure_period(&dir)?;
        self.ensured[idx] = true;
        Ok(())
    }

    fn ensure_export(&self, idx: usize, dir: &Path) -> Result<(), String> {
        let export = self.root.join("export");
        rr_ipc::attr::rr3_attr_write(&export, format!("{idx}\n").as_bytes()).map_err(|e| {
            format!(
                "pwm export 通道 {idx} 写 {} 失败（dtoverlay=pwm-2chan 未开或权限不足）: {e}",
                export.display()
            )
        })?;
        wait_dir(dir)
    }

    fn ensure_period(&self, dir: &Path) -> Result<(), String> {
        if read_u64(&dir.join("period")).unwrap_or(0) != PWM_PERIOD_NS as u64 {
            write_u64(&dir.join("duty_cycle"), 0)?;
            write_u64(&dir.join("period"), PWM_PERIOD_NS as u64)?;
        }
        Ok(())
    }
}

impl Rr3PwmPort for PwmPort {
    fn rr3_pwm_duty(&mut self, channel: Rr3PwmChannel, duty: u32) -> Result<(), String> {
        let idx = match channel {
            Rr3PwmChannel::Pan => 0,
            Rr3PwmChannel::Tilt => 1,
        };
        self.ensure(idx)?;
        let dir = self.root.join(PWM_CHANNELS[idx]);
        let ns = pwm_ticks_to_ns(duty);
        write_u64(&dir.join("duty_cycle"), ns as u64)?;
        write_u64(&dir.join("enable"), if ns == 0 { 0 } else { 1 })
    }
}

/// 等内核生成 sysfs 通道目录（≤50ms；超时点名内核异常，不无限等）。
fn wait_dir(dir: &Path) -> Result<(), String> {
    let t0 = Instant::now();
    while !dir.exists() {
        if t0.elapsed() >= Duration::from_millis(50) {
            return Err(format!(
                "pwm 导出后通道目录 {} 未在 50ms 内出现（内核 sysfs 异常）",
                dir.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}
