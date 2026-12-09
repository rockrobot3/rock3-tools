// SPDX-License-Identifier: Apache-2.0
//! esp32-uart-echo —— UART 板级 round-trip 夹具（ESP32 裸金属）。
//!
//! 职责一，xtensa 运行期 dump（第二重证据）：启动时经 UART0 控制台打印与宿主
//! `ipct003_dump` 逐字节同构的七行（header + 五种 payload 类型整帧 + version），宿主抓取
//! 后与 `rock3-contracts/wire/golden/event-header-128.hex` 对拍——真机运行期编码的物理复核。
//!
//! 职责二，板级 echo：UART2（GPIO16/17，115200）收帧回发——合法帧（128B 头 + payload）
//! 整帧原样回发；坏 magic / reserved 非零 / 超长 payload / 半帧静默拒收并打日志，注入后
//! 不死锁，后续帧经滑动重同步照常收发。
//!
//! 契约字节面单源：编解码直接复用 rr-ipc——`Rr3Header::from_bytes` 校验、
//! `Rr3Header::to_bytes` 出 dump 线上字节、`rr3_body_encode` 出类型前缀体。固件内没有
//! 任何"ESP32 版协议"代码，本文件只写 IO 形状（滑窗重同步、静默超时、回发）。
//! 落点：裸金属（xtensa-esp32-none-elf），不走 espidf std。
//! 模块：`console`（UART0 输出）/ `dump`（golden 七行）/ `echo`（UART2 状态机）。

#![no_std]
#![no_main]

extern crate alloc;

// ESP-IDF app descriptor（espflash 4.x 构镜像硬校验 + IDF 二级引导运行期校验）。
// 段名对表：esp-bootloader-esp-idf 0.1/0.2 宏发 `.rodata_desc.appdesc`（配对更新
// 代 esp-hal 的 rodata.x），而 esp-hal 1.1.2 的 rodata.x 只 KEEP `.flash.appdesc`——
// 直接用宏，产物会被 gc-sections 整段丢弃（批C④ 现场实证：ELF 无该段、espflash
// 拒烧）。故按 1.1.2 的段名手挂静态量：#[used] 防 codegen 削除，字段值与无参宏
// 完全一致（new_internal 为 pub const，Cargo.toml 依赖注释同步此因果）。
#[used]
#[link_section = ".flash.appdesc"]
#[export_name = "esp_app_desc"]
static ESP_APP_DESC: esp_bootloader_esp_idf::EspAppDesc =
    esp_bootloader_esp_idf::EspAppDesc::new_internal(
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_NAME"),
        esp_bootloader_esp_idf::BUILD_TIME,
        esp_bootloader_esp_idf::BUILD_DATE,
        esp_bootloader_esp_idf::ESP_IDF_COMPATIBLE_VERSION,
        0,
        u16::MAX,
        esp_bootloader_esp_idf::MMU_PAGE_SIZE,
    );

/// 调用点统一传 `&mut console` 形式：拥有值取可变借用、`&mut` 参数绑定为
/// `mut console`（参数模式可加 mut），两条路径都落同一写法。
macro_rules! log {
    ($u:expr, $($arg:tt)*) => {
        $crate::console::logk($u, format_args!($($arg)*))
    };
}

mod console;
mod dump;
mod echo;

use crate::dump::boot_dump;
use crate::echo::echo_loop;

// 最小 panic handler：夹具无 backtrace 依赖，死循环即可（板级调试看 reject 日志）。

/// 不可恢复失败的统一停机：不返回半装配态（腾空即停，复位靠按键/BOD）。
fn halt() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    halt()
}

#[esp_hal::main]
fn main() -> ! {
    // 64 KiB 内部堆：payload 回发缓冲按 8 KiB 封顶分配（先验头再分配，见
    // PAYLOAD_CAP）。堆注册是运行时动作，必须在任何分配前执行。
    esp_alloc::heap_allocator!(size: 65536);

    let peripherals = esp_hal::init(esp_hal::Config::default());
    // 串口打开：UART0 = 控制台（GPIO1=TX / GPIO3=RX，devkit USB 板载 CP2102，只写
    // 不读）；UART2 = 链路（GPIO17=TX2 / GPIO16=RX2，方案 §9.2 ① 接线表；115200），
    // 收发拆分后交 echo 状态机。两处都是不可恢复的启动失败：控制台缺则无可打印，
    // 链路缺则先在控制台点名再停机（不 panic，panic 文案在本夹具不落地）。
    let Ok(console) =
        esp_hal::uart::UartTx::new(peripherals.UART0, esp_hal::uart::Config::default())
    else {
        halt()
    };
    let mut console = console.with_tx(peripherals.GPIO1);
    let Ok(link) = esp_hal::uart::Uart::new(peripherals.UART2, esp_hal::uart::Config::default())
    else {
        log!(&mut console, "startup: uart2 init failed — halt");
        halt()
    };
    let link = link.with_tx(peripherals.GPIO17).with_rx(peripherals.GPIO16);
    let (mut rx, mut tx) = link.split();

    boot_dump(&mut console);
    echo_loop(&mut rx, &mut tx, &mut console)
}
