# tools —— 主机侧工具

八类：`cli/`（运维与生成器）、`deploy/`（部署烧录打包）、`sim/`
（x86 联调）、`probes/`（板侧探针与收流）、`firmware/`（各芯片档底座与夹具）、
`libs/`（板侧共享库）、`services/`（常驻中继）、`harness/`（宿主对手件）。

门禁脚本不在本叶：伞仓规约门 `ci/check.sh` 与本叶独立门禁 `ci/leaves/rock3-tools.sh`
都在伞仓 `ci/` 下；本叶只保留工具源码、脚本与说明。`ci/check.sh` 是本地与 CI 同一条
入口，当前步序为 ①/①b/①c/①d/②/②b/②c/③/④/④b/⑤/⑥/⑥b/⑦/⑧/⑨-*（a…ae）/⑩/⑪/⑫/⑬/⑭/⑮/⑯/⑰/⑱/⑲/⑳
（标题沿用方案 D7 的"三检查"语义命名）；步序、命令与每步条数只登记在
[`rock3-docs/process/conventions.md`](../rock3-docs/docs-closed/process/conventions.md) §2。

| 目录 | bin | 用途 |
|---|---|---|
| `cli/rr3-mkmod/` | `rr3-mkmod` | 生成合规模块骨架，落盘**十个文件**（`module.toml` / `config.toml` / `Cargo.toml` / `src/main.rs` / `src/{app,domain,ports,adapters,rpc}/mod.rs` / `README.md`），产出物自动过 schema 校验 |
| `cli/rr3-ctl/` | `rr3-ctl` | 经 UDS 查状态/日志/触发在线升级的运维 CLI（命令面与参数见其 README） |
| `cli/rr3-codegen/` | `rr3-codegen` | 契约真值 → 板侧常量表生成器 |
| `cli/rr3-pack/` | `rr3-pack` | deb 打包器 |
| `cli/rr3-prod/` | `rr3-prod` | 产线工位工具（S47-2）：工位配置校验、扫码动作校验与本地 JSONL 缓存 |
| `deploy/` | — | 部署/烧录/打包/OTA 的 **18 个 .sh**（16 支入口 + `verify-board-config.manifest.sh` / `verify-board-config.selftest.sh` 两支辅助）与 `Containerfile`、`console-log.py`（`audio-rec`、`boot-verify`、`build-onboard`、`build-riscv-image`、`flash-artifact`、`flash-esp32`、`fw-set`、`image-esp32`、`image-pi4b`、`image-smoke`、`install-bundle`、`ota-bundle`、`pack-arm64`、`pack-bundle`、`stage-image`、`verify-board-config`），按名即义；每支脚本头部注释是唯一详注 |
| `sim/rr3-sim/` | `rr3-sim` | mock HAL 设备源 + 假模块，x86 全链路联调 |
| `probes/pi-periph-probe/` | — | 树莓派直连板子的**十五支** Python 探针（全功能冒烟、带宽/混跑压测、U3 digest、帧面残尾、行面 robustness、写前记账、P1 稳健性四探、千次 ping、DoA 判向、舵机运动、声音响应、长跑稳定性、流内 PCM RMS、轨压两点采样），缺省 1.5M 档，`RR3_PROBE_TTY`/`RR3_PROBE_BAUD` 可换口换档；目录 20 个 `.py` = 15 探针 + 5 辅助（公共层 `probe_common.py` / 串口层 `probe_tty.py` / 分析面 `doa_analysis.py` / 生成件 `envelope_gen.py` / 自检册 `doa_probe_selftest.py`）；`probe_common.py` 是波特率解析/开口/收流/帧扫描与字节分类的**唯一实现**（判据口径不得在各脚本里另写一套） |
| `probes/rr3-audio-rec/` | `rr3-audio-rec` | 板面音频 Event 帧 → wav 落盘收流端 |
| `firmware/esp32-periph-base/` | `esp32-periph-base` | ESP32 外设底座档固件：OLED + 双轴舵机 + UART 帧行指令 + I2S 麦（esp 专用工程，归专用门） |
| `firmware/esp32-uart-echo/` | `esp32-uart-echo` | UART 板级 round-trip 裸金属 echo 夹具（esp 专用工程，归专用门） |
| `firmware/espidf-sentinel/` | `espidf-sentinel` | 层③ 真板哨兵：esp-rs std，板内跑 rr-core 运行时（机制核真板消费者） |
| `firmware/espidf-std-hello/` | `espidf-std-hello` | ESP-IDF std 构建链冒烟件：版本钉死对表与三坑复现（见其 README） |
| `firmware/pi-periph-base/` | `pi-periph-base` | 树莓派 4B 板侧五端口后端：UART / I2C / PWM / ADS1115 |
| `libs/periph-mech/` | — | 外设机制核库（lib `periph_mech`，无 bin）：帧收发 / OLED 编码 / 舵机 / 轨压判定，板侧工程共享 |
| `services/rr3-bridge/` | `rr3-bridge` | UART ↔ UDS 字节中继桥：零策略零解析 |
| `services/rr3-gateway/` | `rr3-gateway` | classic 局域网 WebSocket 本地语音网关：ASR/唤醒/LLM/TTS 编排与流式 PCM/动作回传 |
| `harness/rr3-sentinel-harness/` | `rr3-sentinel-harness` | 哨兵宿主对手件：扮总线侧收注册/心跳 |

`rr3-mkmod` 是**独立工程**（`rock3-tools/cli/rr3-mkmod/Cargo.toml` 自带空 `[workspace]`），不在 `rock3-base/runtime` 的 workspace 内：它以路径依赖消费 `rr-registry`，把自己挂进 workspace 会让"生成器"变成"运行时的一部分"。测试用 `cargo test --manifest-path rock3-tools/cli/rr3-mkmod/Cargo.toml` 单独跑，CI 里单列为 ②b。
mkmod 是规约的执行器：命名、模块骨架的十件结构、主题前缀规则都在生成器里强制，而不是靠人记
[`rock3-docs/process/naming.md`](../rock3-docs/docs-rock/process/naming.md)。

**板侧后端目录同形**（2026-11-27 批68 裁定）：承载某个芯片档的板侧底座（今天是
`firmware/esp32-periph-base/` 与 `firmware/pi-periph-base/`）各有一份根 `README.md`，写同一组四件事——端口表、
策略面单点、接线表、未收口；其余主机侧小工具不单立 README，只在上表占一行（一支一行的
唯一说明）。新增板档按此形状落，不再散落第二份专题文档。
