// SPDX-License-Identifier: Apache-2.0
//! 板侧策略量单点（Pi 4B 档）——**只住数据与换算常数，不住机制**。
//!
//! 机制件（`periph-mech`）、端口契约（`rr-periph-proto::ports`）与协议面
//! （`rr-periph-proto`）都不认识本文件；本文件只被适配层（`main`/`ports`/`oled`）
//! 引用。换板/换舵机/换测点 = 只改本文件。

/// 板↔宿主 UART 设备（Raspberry Pi OS：`/dev/serial0` → `ttyAMA0`，PL011）。
pub const UART_DEV: &str = "/dev/serial0";
/// 板↔宿主 UART 波特率（2026-10-30 三线直连定档 1.5M，与宿主同档）。
pub const UART_BAUD: u32 = 1_500_000;
/// 板→宿主写侧等待预算（毫秒；批657）：应答/帧回包都是短行，1s 与其余串口
/// 所有者同档。宿主停读+内核发送队列满时，缺省阻塞写会把单线程控制面永久
/// 挂死——本件无全程看门狗，读侧已有字节超时+无进展预算，写侧此前没有；
/// 置档后回包在预算内显形为短写/错误，控制面继续服务舵机/面板。
pub const UART_WRITE_WAIT_MS: u32 = 1000;

/// Linux i2c-dev 设备（Pi 40-pin 排针 GPIO2/3 = I2C1，OLED + ADS1115 同总线）。
pub const I2C_DEV: &str = "/dev/i2c-1";

/// PWM sysfs 根（`dtoverlay=pwm-2chan` 的 pwmchip0；通道目录 pwm0/pwm1）。
pub const PWM_ROOT: &str = "/sys/class/pwm/pwmchip0";
/// sysfs 通道目录名（通道号 = 目录后缀）。
pub const PWM_CHANNELS: [&str; 2] = ["pwm0", "pwm1"];
/// 舵机帧周期（50Hz）。
pub const PWM_PERIOD_NS: u32 = 20_000_000;
/// 占空比刻度：与经典板 LEDC 14 位分辨率同口径（16384 tick / 20ms）。
/// 机制核产出 tick，端口按本值换算成 sysfs 纳秒——两板的角→tick 表因此逐值相同。
pub const PWM_RESOLUTION_TICKS: u32 = 16384;
/// 舵机脉宽下限（0.5ms，14 位刻度）。
pub const DUTY_MIN_TICKS: u32 = 410;
/// 舵机脉宽上限（2.5ms，14 位刻度）。
pub const DUTY_MAX_TICKS: u32 = 2048;
/// 缓速步进（度）与步间等待（ms）：电源软启动策略。
pub const SERVO_SLEW_STEP_DEG: u32 = 2;
pub const SERVO_SLEW_STEP_MS: u64 = 20;

/// SSD1306 7 位从地址。
pub const OLED_ADDR: u8 = 0x3C;
/// 文本行数（3 行文本 + 1 行角度）与每行列数。
pub const OLED_ROWS: usize = 4;
pub const OLED_COLS: usize = 21;
/// 初始亮度（中档：满亮大面亮点会反噬 I2C，与经典板同口径）。
pub const OLED_CONTRAST: u8 = 0x4F;
/// I2C 事务重试次数与间隔；整页重写轮数 / 分块字节数 / 块间隔。
pub const I2C_RETRY: u32 = 3;
pub const I2C_RETRY_DELAY_MS: u64 = 5;
pub const I2C_PAGE_ATTEMPTS: u32 = 3;
pub const I2C_PAGE_CHUNK: usize = 32;
pub const I2C_CHUNK_GAP_MS: u64 = 1;

/// ADS1115 7 位从地址（ADDR 接地 = 0x48）。
pub const ADS1115_ADDR: u8 = 0x48;
/// 轨压测点通道（A0；`Rr3AdcPort::pin` 的对账参数）。
pub const ADS1115_RAIL_CHANNEL: u8 = 0;
/// ADS1115 单端 A0（MUX=100：AIN0 vs GND）+ ±4.096V 量程 + 128SPS + 单次转换 +
/// 比较器关闭（0xC383）。旧值 0x8383 的 MUX=000 是差分 AIN0–AIN1，与"单端 A0"不符。
pub const ADS1115_CONFIG: [u8; 2] = [0xC3, 0x83];
/// 单次转换等待（128SPS ≈ 7.8ms；取 12ms 留裕量）。
pub const ADS1115_WAIT_MS: u64 = 12;
/// 5V 轨 2:1 分压比（外部 2×10k）。
/// 2026-11-05 实测本机 ADS1115 模块输入端不跟踪中点：中点 2.62V 稳定，芯片重复
/// 读数对应 AIN0 1.69–1.71V（RAIL 4544–4595mV），与 DMM 5.25V 不符；该模块不用于
/// N43-4 验收。换直入型模块后按本 2:1 重测。（旧配置字 MUX=000 实为差分
/// AIN0–AIN1，已按单端 A0 修正为 0xC383。）
pub const RAIL_DIVIDER_NUM: u32 = 2;
pub const RAIL_DIVIDER_DEN: u32 = 1;
/// 轨压阈值（无表缺省；S07-A 合法标定表优先覆盖，S12 回填真值只换表值不改形）。
pub const RAIL_MILD_MV: u16 = 4_600;
pub const RAIL_SEVERE_MV: u16 = 4_400;
/// 轨压拒动闸**无表缺省**（S07-A 起退化为缺省值，不再是硬开关）：无合法标定表时
/// 不武装（与现状等价，只观测不拒动）；合法标定表装载后由 `rail_cal` 武装并驱动
/// 分压比/双阈值。
pub const RAIL_GATE_ARMED: bool = false;
/// 5V 轨标定表路径（S07-A 装配数据注入）：JSON schema v1（`rail_cal.rs` 钉死形状）。
/// 表缺/读失败/形状漂移/阈值越界 → 不武装并点名（fail-closed）。
pub const RAIL_CAL_PATH: &str = "/etc/rr3/rail-cal.json";
/// 轨压周期采样间隔（主循环空闲拍）。
pub const RAIL_SAMPLE_PERIOD_MS: u64 = 500;

/// 板侧绑定对账锚（`rr3.set_bindings` 注入值与此逐键判等；不齐只计数不拒收）。
pub const BIND_I2C_SDA: u8 = 2;
pub const BIND_I2C_SCL: u8 = 3;
pub const BIND_UART2_TX: u8 = 14;
pub const BIND_UART2_RX: u8 = 15;

/// 行面预算（半行超时与每行上限）。
pub const FIRST_BYTE_TIMEOUT_MS: i32 = 10;
pub const LINE_BYTE_TIMEOUT_MS: i32 = 50;
pub const LINE_MAX: usize = 128;
/// 帧面坏帧后的残尾吞净上限。
pub const FRAME_DRAIN_MAX: usize = 4096;
/// 帧内**无进展预算**（连续几拍 `LINE_BYTE_TIMEOUT_MS` 无字节即判半帧断线）。
/// 与 `read_line` 同款：帧内字节间隔是微秒级，两拍（≈100ms）无字节只能是对端
/// 停手/丢字节——继续等就等于控制面永久挂死（旧版阻塞读的真实后果）。
pub const FRAME_GAP_BUDGET: u32 = 2;

/// 环境覆盖键（应急；缺省即本文件常数）。
pub const ENV_UART_DEV: &str = "RR3_PI_UART";
pub const ENV_UART_BAUD: &str = "RR3_PI_BAUD";
pub const ENV_I2C_DEV: &str = "RR3_PI_I2C_DEV";
pub const ENV_PWM_ROOT: &str = "RR3_PI_PWM_ROOT";
/// 5V 轨标定表路径覆盖键（S07-A；缺省 [`RAIL_CAL_PATH`]）。
pub const ENV_RAIL_CAL: &str = "RR3_PI_RAIL_CAL";

/// 5V 轨标定表装载（Pi 档，装配数据注入）：env 覆盖路径缺省 [`RAIL_CAL_PATH`]；
/// 表缺/读失败/坏表 → 不武装并点名（fail-closed），返回 `None`。
/// 带帽读走 `rr_ipc::read::rr3_text_read`（64 KiB 上界 + 单 fd 形制门：符号链接/
/// FIFO/设备拒打开——旧写法 `File::open` 遇 FIFO 会在上电面永久阻塞）。
pub fn rr3_rail_cal_load() -> Option<crate::rail_cal::Rr3RailCal> {
    let path = env_str(ENV_RAIL_CAL, RAIL_CAL_PATH);
    let text = rr_ipc::read::rr3_text_read(std::path::Path::new(&path), 64 * 1024);
    let label = text
        .as_ref()
        .err()
        .map_or_else(|| path.clone(), |e| format!("{path}（读取失败: {e}）"));
    crate::rail_cal::rr3_rail_cal_text(text.ok().as_deref(), &label)
}

/// 读取字符串环境覆盖（trim 后非空才生效）；非 UTF-8 经 `rr_ipc::rr3_env_utf8`
/// 点名后按未设回落缺省（不静默把坏值当未设）。
pub fn env_str(key: &str, default: &str) -> String {
    let raw = rr_ipc::rr3_env_utf8(key, std::env::var_os(key)).unwrap_or_else(|e| {
        eprintln!("pi-periph-base: {e}（按未设回落缺省 {default}）");
        None
    });
    raw.map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// 读取整数环境覆盖（解析失败按缺省；值域由消费面判）；非 UTF-8/非数值均
/// 点名后回落缺省（与 rrd 数值 env 同口径）。
pub fn env_u32(key: &str, default: u32) -> u32 {
    let Some(v) = rr_ipc::rr3_env_utf8(key, std::env::var_os(key)).unwrap_or_else(|e| {
        eprintln!("pi-periph-base: {e}（按非法回落缺省 {default}）");
        None
    }) else {
        return default;
    };
    v.trim().parse::<u32>().unwrap_or_else(|_| {
        eprintln!("pi-periph-base: {key}={v:?} 非法（非 u32），回落缺省 {default}");
        default
    })
}

/// 占空 tick → sysfs 纳秒（纯换算；刻度 = 14 位分辨率）。
pub fn pwm_ticks_to_ns(ticks: u32) -> u32 {
    ((ticks as u64) * (PWM_PERIOD_NS as u64) / (PWM_RESOLUTION_TICKS as u64)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pwm_ticks_map_ns() {
        assert_eq!(pwm_ticks_to_ns(0), 0);
        assert_eq!(pwm_ticks_to_ns(DUTY_MAX_TICKS), 2_500_000);
        assert_eq!(pwm_ticks_to_ns(DUTY_MIN_TICKS), 500_488);
    }

    /// env 非 UTF-8 收口（S49-259）：坏值点名后按未设回落缺省，不静默当未设；
    /// 合法值 trim 直取、非数值回落缺省、未设回缺省。
    #[cfg(unix)]
    #[test]
    fn env_non_utf8_default() {
        use std::os::unix::ffi::OsStringExt;
        let key = "RR3_TEST_PI_PERIPH_BAD";
        std::env::set_var(key, std::ffi::OsString::from_vec(vec![0xff]));
        assert_eq!(env_str(key, "dflt"), "dflt");
        assert_eq!(env_u32(key, 7), 7);
        std::env::set_var(key, " 9 ");
        assert_eq!(env_u32(key, 7), 9);
        assert_eq!(env_str(key, "dflt"), "9");
        std::env::set_var(key, "abc");
        assert_eq!(env_u32(key, 7), 7);
        std::env::remove_var(key);
        assert_eq!(env_u32(key, 7), 7);
        assert_eq!(env_str(key, "dflt"), "dflt");
    }

    /// 标定表读面形制门：普通文件合法表可装载；超 64 KiB 拒；符号链接拒跟随；
    /// FIFO 拒打开不阻塞（旧 `File::open` 遇 FIFO 在上电面永久挂死）。
    #[test]
    fn rail_cal_read_form_gate() {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rr3-railcal-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.json");
        let text = r#"{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,"mild_mv":4600,"severe_mv":4400}"#;
        std::fs::write(&good, text).unwrap();
        std::env::set_var(ENV_RAIL_CAL, &good);
        assert!(rr3_rail_cal_load().is_some(), "普通文件合法表应装载");
        let big = dir.join("big.json");
        std::fs::write(&big, format!("{text}{}", " ".repeat(64 * 1024))).unwrap();
        std::env::set_var(ENV_RAIL_CAL, &big);
        assert!(rr3_rail_cal_load().is_none(), "超 64 KiB 上界按坏档拒");
        let link = dir.join("link.json");
        std::os::unix::fs::symlink(&good, &link).unwrap();
        std::env::set_var(ENV_RAIL_CAL, &link);
        assert!(rr3_rail_cal_load().is_none(), "符号链接拒跟随");
        let fifo = dir.join("cal.fifo");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if made {
            std::env::set_var(ENV_RAIL_CAL, &fifo);
            assert!(rr3_rail_cal_load().is_none(), "FIFO 拒打开不阻塞");
        }
        std::env::remove_var(ENV_RAIL_CAL);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
