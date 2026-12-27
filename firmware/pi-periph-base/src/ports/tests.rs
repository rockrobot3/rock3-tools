// SPDX-License-Identifier: Apache-2.0
//! ports 的单测（自同名单测模块原样抽出，判据不变）。

use std::fs;
use std::io::{Read, Write};
use std::os::unix::io::FromRawFd;
use std::path::PathBuf;

use rr_ipc::{Rr3ByteStream, Rr3Frame, Rr3FrameBuf};
use rr_periph_proto::{rr3_bridge_call, rr3_bridge_decode, RR3_SERVO_TOPIC};
use serde_json::json;

use super::test_support::fake;
use super::*;
use crate::board::{pwm_ticks_to_ns, PWM_CHANNELS, PWM_PERIOD_NS};
use crate::board::{
    ADS1115_ADDR, DUTY_MAX_TICKS, DUTY_MIN_TICKS, RAIL_DIVIDER_DEN, RAIL_DIVIDER_NUM,
};
use rr_periph_proto::ports::{Rr3PwmChannel, Rr3PwmPort};

// ----- UART：pty 帧回环（真实 open(path) 入口；帧层与端口共用同一 conn） -----

extern "C" {
    /// pty 对（测试伪串口）。macOS libSystem / glibc ≥2.34 直接提供。
    fn openpty(
        amaster: *mut i32,
        aslave: *mut i32,
        name: *mut i8,
        termp: *const std::ffi::c_void,
        winp: *const std::ffi::c_void,
    ) -> i32;
}

fn pty_pair() -> (fs::File, fs::File, PathBuf) {
    let mut master = 0i32;
    let mut slave = 0i32;
    let mut name = [0i8; 128];
    // SAFETY：三个出参都是本栈合法内存，其余按 NULL 传。
    let rc = unsafe {
        openpty(
            &mut master,
            &mut slave,
            name.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(rc, 0, "openpty 失败: {}", std::io::Error::last_os_error());
    let len = name
        .iter()
        .position(|&c| c == 0)
        .expect("openpty name 未 NUL 结尾");
    let bytes: Vec<u8> = name[..len].iter().map(|&c| c as u8).collect();
    let path = PathBuf::from(String::from_utf8(bytes).expect("pty 路径非 UTF-8"));
    // SAFETY：master/slave 是 openpty 刚出的合法 fd，各自 File 接管并负责 close。
    unsafe {
        (
            fs::File::from_raw_fd(master),
            fs::File::from_raw_fd(slave),
            path,
        )
    }
}

/// UART 端口 + 帧面真值：宿主帧整帧写入 → 板侧 conn 收帧 → 应答帧整帧回读。
/// 这里同时证明 `Rr3UartConn` 经 rr-ipc blanket 自动满足 [`Rr3UartPort`]。
#[test]
fn uart_frame_via_pty() {
    fn assert_uart_port<T: rr_periph_proto::ports::Rr3UartPort>() {}
    assert_uart_port::<Rr3UartConn>();

    let (mut master, _slave_keepalive, path) = pty_pair();
    let mut conn = Rr3UartConn::open_with_baud(&path, 115_200).expect("pty slave 打开失败");
    let req_frame = rr3_bridge_call(7, RR3_SERVO_TOPIC, &json!({ "angle_deg": 95 }));
    let req_bytes = Rr3FrameBuf::try_from(&req_frame)
        .expect("夹具帧须自洽")
        .rr3_as_sealed_bytes()
        .expect("请求帧须已 seal")
        .to_vec();
    master.write_all(&req_bytes).expect("写宿主帧失败");

    let req = periph_mech::frame::frame_recv(&mut conn).expect("板侧收帧/协议门必须过");
    assert_eq!(req.id, 7);
    assert_eq!(req.topic, RR3_SERVO_TOPIC);
    assert_eq!(req.args["angle_deg"], 95);

    periph_mech::frame::frame_send_response(
        &mut conn,
        &req,
        Ok(json!({ "angle_deg": 95, "move_ms": 0 })),
        &MonotonicClock,
    )
    .expect("应答帧写出失败");
    // 首次写带空闲前导 `\n`（rr-ipc 的 1.5M 线面处置），跳过后读整帧。
    let mut pre = [0u8; 1];
    master.read_exact(&mut pre).expect("读前导失败");
    assert_eq!(pre[0], 0x0A, "空闲后首发必须带 \\n 前导");
    let resp_frame_len = {
        let resp =
            rr_periph_proto::rr3_resp_frame(&req, Ok(json!({ "angle_deg": 95, "move_ms": 0 })), 0);
        rr_ipc::rr3_frame_to_bytes(&resp)
            .expect("应答帧长度可算")
            .len()
    };
    let mut got = vec![0u8; resp_frame_len];
    master.read_exact(&mut got).expect("读应答帧失败");
    let mut cursor = std::io::Cursor::new(got);
    let frame_buf = rr_ipc::rr3_framebuf_read(&mut cursor).expect("应答字节须能进帧缓冲");
    let frame = Rr3Frame::try_from(frame_buf).expect("应答帧还原失败");
    let (ty, body) = rr_ipc::rr3_body_split(&frame.payload).expect("payload 前缀合法");
    let v = rr3_bridge_decode(ty, &body, 7).expect("宿主应答门必须过");
    assert_eq!(v["angle_deg"], 95);
}

/// 帧内断流必须**有界退出**（批B15）：旧版帧面走阻塞 `Read`（VMIN=1、无
/// VTIME），半帧后对端不再给字节就永久停在 128B 头里，控制面只能整机重启。
/// 判据是"拒绝 + 有时间上界"，不是某个具体错误码——任何 `Err` 都让调用方
/// 残尾吞净后复位失步，这正是坏帧可恢复的形状。读取放独立线程 + 主线程
/// 限时收：**回归时测试不会自己挂死**，而是明确报出"没有上界"。
#[test]
fn frame_read_half_out() {
    let (mut master, _slave_keepalive, path) = pty_pair();
    let mut conn = Rr3UartConn::open_with_baud(&path, 115_200).expect("pty slave 打开失败");
    master
        .write_all(&[rr_periph_proto::RR3_MAGIC_FIRST, 0x00, 0x00, 0x00])
        .expect("写半帧失败");
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut io = crate::uart::UartIo {
            uart: &mut conn,
            pre: Some(rr_periph_proto::RR3_MAGIC_FIRST),
        };
        let _ = tx.send(periph_mech::frame::frame_recv(&mut io).is_err());
    });
    let rejected = rx
        .recv_timeout(std::time::Duration::from_secs(3))
        .expect("半帧读取没有上界（旧版会永久阻塞）：控制面永久挂死的同一缺陷");
    assert!(rejected, "半帧不得当完整帧放行");
    let _ = worker.join();
}

/// 空缓冲读不得吞掉 pre 字节：预读字节须留到下一次非空读。
#[test]
fn read_empty_keeps_pre() {
    let (_master, _slave_keepalive, path) = pty_pair();
    let mut conn = Rr3UartConn::open_with_baud(&path, 115_200).expect("pty slave 打开失败");
    let mut io = crate::uart::UartIo {
        uart: &mut conn,
        pre: Some(0xAB),
    };
    let mut none: [u8; 0] = [];
    assert_eq!(io.rr3_read_into(&mut none), 0);
    let mut one = [0u8; 1];
    assert_eq!(io.rr3_read_into(&mut one), 1);
    assert_eq!(one[0], 0xAB, "空读不得吞掉 pre 字节");
}

/// 板→宿主写预算（批657）：宿主停读灌满 pty 发送队列后，回复写必须在预算内
/// 以 `TimedOut` 显形——旧实现阻塞在 `write(2)` 上，单线程控制面永久挂死
/// （本件无全程看门狗，读侧已有字节超时+无进展预算，写侧此前没有）。
#[test]
fn uart_write_budget() {
    let (_master, _slave_keepalive, path) = pty_pair();
    let mut conn = rr3_open_budgeted(&path, 115_200).expect("pty slave 打开失败");
    let chunk = [0u8; 4096];
    let t0 = std::time::Instant::now();
    let mut err = None;
    for _ in 0..512 {
        if let Err(e) = conn.write_all(&chunk) {
            err = Some(e);
            break;
        }
    }
    let e = err.expect("2MiB 未灌满发送队列：写预算未生效（旧实现会阻塞控制面）");
    assert_eq!(
        e.kind(),
        std::io::ErrorKind::TimedOut,
        "写预算耗尽必须 TimedOut: {e}"
    );
    assert!(
        t0.elapsed() >= std::time::Duration::from_millis(800),
        "必须等满预算才回错={:?}",
        t0.elapsed()
    );
}

// ----- I2C / ADS1115 -----
#[test]
fn i2c_port_transaction() {
    let (bus, f) = fake();
    let mut port = bus.clone();
    port.rr3_i2c_write(0x3C, &[0x00, 0xAE])
        .expect("写事务应转发");
    assert_eq!(f.borrow().writes, vec![(0x3C, vec![0x00, 0xAE])]);
}

/// ADS1115：配置字 = 0xC383（单端 A0 MUX=100/±4.096V/单次/128SPS/比较器关）；
/// raw 20960（A0=2.62V，直入模块目标向量）→ 轨压 5240mV（2:1 分压）。
#[test]
fn ads1115_cfg_conv() {
    let (bus, f) = fake();
    f.borrow_mut().read_data = vec![0x51, 0xE0];
    let mut ads = Ads1115::new(bus, ADS1115_ADDR, RAIL_DIVIDER_NUM, RAIL_DIVIDER_DEN);
    let (rail_mv, raw) = ads.read_rail().expect("在位件必须读回");
    assert_eq!(raw, 20_960);
    assert_eq!(rail_mv, 5_240);
    {
        let f = f.borrow();
        assert_eq!(f.writes[0].0, ADS1115_ADDR);
        assert_eq!(f.writes[0].1, vec![0x01, 0xC3, 0x83]);
        assert_eq!(f.reads, vec![(ADS1115_ADDR, 0x00)]);
    }
}

/// 无器件/坏总线：`rail` 回 Err 且点名 ADS1115，不 panic；错通道点名拒。
#[test]
fn ads1115_err_panic() {
    let (bus, f) = fake();
    f.borrow_mut().read_err = Some("NACK".into());
    let mut ads = Ads1115::new(bus, ADS1115_ADDR, RAIL_DIVIDER_NUM, RAIL_DIVIDER_DEN);
    let e = ads.read_rail().expect_err("无器件必须 Err");
    assert!(e.contains("ADS1115"), "{e}");
    assert!(e.contains("NACK"), "{e}");

    let absent = RailSensor::Absent("总线不可用".into());
    let mut sensor = absent;
    let e = sensor
        .rr3_adc_read_mv(ADS1115_RAIL_CHANNEL)
        .expect_err("缺席必须 Err");
    assert!(e.contains("ADS1115 未装配"), "{e}");
    let e = sensor.rr3_adc_read_mv(34).expect_err("错通道必须拒");
    assert!(e.contains("拒绝通道 34"), "{e}");
}

// ----- PWM -----

fn pwm_fixture() -> (PathBuf, PwmPort) {
    let root = std::env::temp_dir().join(format!(
        "rr3-pi-pwm-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("建 PWM 临时根失败");
    for dir in PWM_CHANNELS {
        let d = root.join(dir);
        fs::create_dir_all(&d).expect("建通道目录失败");
        fs::write(d.join("period"), "0\n").expect("写 period 失败");
        fs::write(d.join("duty_cycle"), "0\n").expect("写 duty 失败");
        fs::write(d.join("enable"), "0\n").expect("写 enable 失败");
    }
    (root.clone(), PwmPort::new(root))
}

/// tick → sysfs 纳秒：1229 tick（90°）= 1,500,244ns；0 = 释放（enable 0）。
#[test]
fn pwm_duty_ns_zero() {
    let (root, mut pwm) = pwm_fixture();
    assert_eq!(pwm_ticks_to_ns(0), 0);
    assert_eq!(pwm_ticks_to_ns(DUTY_MIN_TICKS), 500_488);
    assert_eq!(pwm_ticks_to_ns(DUTY_MAX_TICKS), 2_500_000);

    pwm.rr3_pwm_duty(Rr3PwmChannel::Pan, 1229)
        .expect("pan 写占空失败");
    let duty = read_u64(&root.join("pwm0").join("duty_cycle")).unwrap_or(0);
    assert_eq!(duty, 1_500_244, "90° 应为 1.500244ms");
    assert_eq!(
        read_u64(&root.join("pwm0").join("period")).unwrap_or(0),
        PWM_PERIOD_NS as u64
    );
    assert_eq!(read_u64(&root.join("pwm0").join("enable")).unwrap_or(0), 1);

    pwm.rr3_pwm_duty(Rr3PwmChannel::Tilt, 0)
        .expect("tilt 释放失败");
    assert_eq!(
        read_u64(&root.join("pwm1").join("duty_cycle")).unwrap_or(1),
        0
    );
    assert_eq!(read_u64(&root.join("pwm1").join("enable")).unwrap_or(1), 0);
    let _ = fs::remove_dir_all(&root);
}

/// 根不在位：export 写失败必须回 Err 并点名（不 panic、不静默）。
#[test]
fn pwm_miss_root_err() {
    let mut pwm = PwmPort::new("/nonexistent/rr3-pi-pwmchip");
    let e = pwm
        .rr3_pwm_duty(Rr3PwmChannel::Pan, 1229)
        .expect_err("缺 sysfs 根必须 Err");
    assert!(e.contains("pwm export"), "{e}");
}

// ----- Clock -----

#[test]
fn clock_nondecreasing() {
    let c = MonotonicClock;
    let a = c.rr3_now_ns();
    std::thread::sleep(Duration::from_millis(5));
    let b = c.rr3_now_ns();
    assert!(b >= a, "单调时钟不得回退: {a} -> {b}");
    assert!(b > a, "5ms 间隔必须可辨: {a} -> {b}");
}

/// sysfs 读数带上界（批829）：超界按不可读处理，不整读（板侧常驻内存）。
#[test]
fn read_cap_oversize() {
    let dir = std::env::temp_dir().join(format!("rr3-pi-pwm-cap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join("duty_cycle");
    fs::write(&p, vec![b'9'; (RR3_PWM_READ_MAX + 1) as usize]).unwrap();
    assert_eq!(read_u64(&p), None, "超界读数按不可读处理");
    fs::write(&p, "1500\n").unwrap();
    assert_eq!(read_u64(&p), Some(1500), "正常读数不受影响");
    let link = dir.join("link");
    std::os::unix::fs::symlink(&p, &link).unwrap();
    assert_eq!(read_u64(&link), None, "符号链接拒跟随（单 fd 形制门）");
    let _ = fs::remove_dir_all(&dir);
}

/// 写面形制门（N-35）：符号链接拒写穿、FIFO 拒写不阻塞。
#[test]
fn write_form_gate() {
    let dir = std::env::temp_dir().join(format!("rr3-pi-pwm-wr-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let target = dir.join("target");
    fs::write(&target, "keep").unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let e = write_u64(&link, 7).expect_err("符号链接必须拒写");
    assert!(e.contains("不是普通文件"), "{e}");
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "keep",
        "目标不得被写穿"
    );
    let fifo = dir.join("fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if made {
        let t0 = std::time::Instant::now();
        assert!(write_u64(&fifo, 7).is_err(), "FIFO 必须拒写");
        assert!(t0.elapsed() < Duration::from_secs(1), "不得阻塞");
    }
    let _ = fs::remove_dir_all(&dir);
}

/// I2C 开口形制门（N-35）：符号链接与普通文件拒，错误点名路径。
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
#[test]
fn i2c_open_form_gate() {
    let dir = std::env::temp_dir().join(format!("rr3-pi-i2c-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let reg = dir.join("not-a-dev");
    fs::write(&reg, b"").unwrap();
    let e = match linux_i2c::LinuxI2c::open(reg.to_str().unwrap()) {
        Ok(_) => panic!("普通文件必须拒开"),
        Err(e) => e,
    };
    assert!(e.contains("不是字符设备"), "{e}");
    let link = dir.join("i2c-link");
    std::os::unix::fs::symlink("/dev/null", &link).unwrap();
    let e = match linux_i2c::LinuxI2c::open(link.to_str().unwrap()) {
        Ok(_) => panic!("符号链接必须拒开"),
        Err(e) => e,
    };
    assert!(e.contains("不是字符设备"), "{e}");
    let _ = fs::remove_dir_all(&dir);
}
