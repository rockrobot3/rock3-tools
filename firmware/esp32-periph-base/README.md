# esp32-periph-base —— 外设底座档（0.0.5 增补轮五 批B）

espidf std 固件：SSD1306 OLED（I2C）+ 云台双轴舵机（LEDC PWM）+ UART2 行指令面。
**批B 不进城**（不依赖 rr-ipc/rr-core）——批C 在本 crate 上加哨兵面换能力帧，批D 加 I2S（全案 §4/§5）。

**控制面/运行面分离**（0.0.5 现场处置续批）：控制面线程独占 UART2（解析/校验/改状态/
推作业/回包，不碰慢外设），运行面线程独占 I2C0+LEDC（执行硬件作业 + 自主节拍）——
慢 I2C/舵机整定不阻塞命令吞吐（消"卡顿"）。**舵机串行降级**：复合动作先 pan 到位 →
整定 200ms → 再 tilt（任一时刻只驱动一轴），削板载 5V 直供峰值电流。
**舵机缓速软启动**：每轴按 2°/20ms（=100°/s）逐档逼近目标，把整段跳变的电流尖峰
摊成涓流。**供电分时仲裁（板载 5V 直供档的根因修复）**：见下节。

## 构建（专用门）

```bash
bash ci/platform/esp32-periph-base-check.sh
```

SKIP 纪律同 espidf-sentinel-check.sh（esp 工具链/ldproxy/ESP-IDF v5.2.2/esp-clang 缺位 = SKIP 明说）。

## 测试面（宿主可跑 vs xtensa 真板，0.0.8 如实登记）

本 crate 共 64 条 `#[test]`。本机/普通开发机无 `cargo +esp` 与 ESP-IDF v5.2.2 时，
xtensa 测试只能由专用门 ⑧/⑧b `cargo +esp test --no-run` **编译**，**不冒充已执行**。

- **宿主可跑腿（25 条纯逻辑）**：
  `cargo test --locked --manifest-path rock3-tools/libs/periph-mech/Cargo.toml`
  的 `tests/esp_pure.rs` 以 `#[path]` 直接编入 `atoms/{capture,face,servo}/mech.rs`
  与 `src/rail_cal.rs`，运行其中 25 条内联用例（另加 1 条行程中位守护）；不复制源码、
  不改板侧实现。该腿随伞仓门 ⑥ 每次 `cargo test` 真跑。
- **本轮宿主腿抓出的真实缺陷**：`atoms/capture/mech.rs` 的 `dc_chunk_boundaries`
  原按 2 字节分块却索引 `pair[2]/pair[3]`（越界 panic），此前"只编不跑"从未暴露；
  已改为 `chunks_exact(4)` 按帧取 L/R。
- **仍归 xtensa/真板的 39 条**：依赖 `esp-idf-sys`/NVS/`esp_http_server`/I2S/
  `crate::state` 等平台面（`cred`、`cloud/cfg`、`dialog`、`httpd`、`mic/voice`、
  `playout`、`autonomy`、`speaker`）。后续落地方案：① 继续把其中的纯函数
  （配置/JSON 校验、路由解析等）析出到 `periph-mech` 等宿主 crate 并补宿主用例；
  ② 开发机/CI 装齐 esp 工具链后用 `cargo +esp test --features spk-tone,autonomy`
  配真板 runner 执行剩余 39 条并留回执；③ 专用门把宿主腿纳入（`ci/` 属伞仓，
  本轮不改）；④ 真板标定/整片实烧仍按"待硬件"登记，不在此冒领。

## 供电分时仲裁（板载 5V 直供档，2026-10-12 真板实锤的根因修复）

现场已改为**舵机走板载 5V 直供**（无 UBEC、无额外硬件）。真板实测出一条硬机理：

> **SSD1306 的电荷泵电流与舵机的保持电流在同一 5V 轨上不能共存。**
> 两轴一激磁，OLED 的页写/命令笔即恒 `ESP_FAIL`（NACK）；**把 duty 掉到 0，同一笔
> 立刻 Ok**。且激磁越久越顽固——一度到"掉 duty 也不复"，需重走 `oled_init`
> 才救回。附注：地址单笔探测在总线已死时仍"通过"（弱上拉下的**假 ACK**），
> 单用它判活会被骗。

固件据此做**供电分时仲裁**（运行面单线程，渲染与移动本就串行）：

| 机制 | 落点 | 作用 |
|---|---|---|
| 舵机让位 | [`RtPeriph::servo_release()`](src/periph.rs)，在 [`runtime_loop`](src/runtime.rs) 每次动作收尾调用 | 除"正在移动/扫描"外**一律 duty=0**，把 5V 轨整段让给 OLED |
| I2C 强制重同步 | `i2c_bus_recover(true)`，紧随让位 | 无条件打 9 SCL 时钟 + STOP——舵机电机换向噪声会在**空闲期**把从机 I2C 状态机顶进半途态（此时 SDA 仍高，"只在 SDA 低时打时钟"的条件版救不回来） |
| 亮度降级阶梯 | `OLED_CONTRAST_LEVELS` = 0x4F→0x3F→0x2F→0x1F | 整屏渲染失败即降一档重来（boot 首帧通常会自降一档到 0x3F，之后稳定） |
| 整页重写 + 分块 | `oled_page`：≤32B/笔（硬件 FIFO），整页重来 2 次 | 丢拍后从机列指针会错位，必须从确定性起点重写整页 |

**代价（如实登记）**：舵机在两次命令之间**不保持激磁**，位姿靠齿轮摩擦维持，
长时间静置可能缓慢下沉；`WANDER` 期间每步只激磁 ~20ms、随即让位，故云台是"碎步"
逼近而非连续平滑扫摆。**想要"持续保持位姿 + OLED 同时稳定"必须上硬件**：舵机独立
UBEC 5V 轨，或至少在 OLED 模块 VCC/GND 就近并一颗 ≥100µF 电解 + 0.1µF 陶瓷。
判据见 0.0.5 §4 批B 四件套 ④（堵转时 UBEC ≥4.7V）。

## 5V 轨电压监测与欠压判定（方案A Q1+Q2，批M 步2/步3）

BOD 根因链的**观测 + 响应手段**：这条 5V 轨此前无任何采样，欠压既看不见也响应不了。本档加
ADC1_CH6 @ GPIO34 采样轨压，按「**机制与策略分离**」落两处：

| 面 | 落点 | 内容 |
|---|---|---|
| 策略 | [`board.rs`](src/board.rs) `ADC_*` / `RAIL_*` 常量区 | 引脚 / 分压比（**2:1 已回填**，2026-11-27 订正原"占位 1:1"）/ 采样节拍 / ADC 衰减·分辨率·标定 / 双阈值（`RAIL_MILD_MV`/`RAIL_SEVERE_MV`，**占位待标定**）/ 接闸（`RAIL_GATE_ARMED`） |
| 机制 | [`power.rs`](src/power.rs) | `RailMonitor` 读 ADC 一次 + 按分压比换算回轨压 mV；`tier_of` 双阈值电平分类；`RailJudge` 一核两条线（rr-mech `Rr3LowEdge` ×2）产越阈事件 |

运行面自主节拍每 `RAIL_SAMPLE_PERIOD_MS` 周期采一次：喂判定核 → 写
`PeriphState.rail_mv/rail_raw/rail_tier`（`INFO` 观测），越阈（**向下档变**）打站并累加
`rail_low_events`；`RAIL` 命令另可点名**即刻**采一次。**装配失败不 panic**（照 OLED init
纪律）——`RtPeriph.rail = None` 时采样路径回 Err，不冒领读数。

**判定核（步3）**：双阈值 `RAIL_SEVERE_MV < RAIL_MILD_MV`。**重度欠压 → 执行面拒动**
（MC-5 语义：`servo_set` 点名拒收、**妆面 OLED 不禁**、**回阈解禁不自动重放**）；**轻度
欠压 → 维持既有串行降级**（pan→整定→tilt，本就常开）；**正常 → 直通**。越阈事件用
rr-mech 安全核 `Rr3LowEdge` **两实例**（一核两条线）产——"越阈一次一段、严格回阈才重新
武装"的语义钉死在安全核内，调用方只能喂电压不能改语义。

**接闸纪律（S07-A 起由标定表数据驱动；`RAIL_GATE_ARMED=false` 退化为无表缺省）**：
分压比与阈值仍是**占位待标定**，且 GPIO34 测点**非必接线**——浮空/未标定下 ADC 可能读到
近 0 的**伪欠压**，若直接接闸会把正常运动误判打死（把能跑的板变砖）。故**无合法标定表
时不武装**（档位照算照看、越阈照打站，只观测不拒动）；构建时以 `RR3_ESP32_RAIL_CAL`
指向 schema v1 JSON（`{"schema":"rr3.rail_cal.v1","divider_num":2,"divider_den":1,
"mild_mv":4600,"severe_mv":4400}`）注入合法标定表才可武装并驱动分压比/双阈值；表缺/
形状漂移/阈值越界 → 拒装不武装并点名（fail-closed）。真板接分压测点、与万用表对拍
（≤2%）出标定表后（S12/S07-B）才武装。**无真板证据前不武装、不 claim**。真板欠压注入
验收（判据④堵转 UBEC≥4.7V）**待硬件**。

## 接线（与 0.0.7 实测接线零冲突）

| 外设 | 引脚 | 备注 |
|---|---|---|
| OLED SSD1306 0.96" | VCC→3V3 · GND→GND · SCL→GPIO22 · SDA→GPIO21 | I2C0 @100kHz，地址 0x3C（400k 在长跳线/弱上拉下时序边际，真板实录页写 ESP_FAIL，降 100k；50k 更差——老 I2C 驱动的低速档是反直觉的坏档） |
| 舵机 pan（水平） | 信号→GPIO32 · 电源→**板载 5V（现场档-甲首选：5V/3A 充电头直喂本排针）** · GND→共地 | 正式装机改独立轨（见"供电档位"节，堵转 ~700mA/只） |
| 舵机 tilt（俯仰） | 信号→GPIO33 · 电源→**板载 5V（现场档-甲首选：5V/3A 充电头直喂本排针）** · GND→共地 | 独立轨时 UBEC/板/舵机单点共地（铁律） |
| UART2 指令面 | GPIO18→CP2102 RXD · GPIO19←CP2102 TXD · GND→共地 | **1500000（1.5M，2026-10-30 定档；此前 921600）**（Q1=(a) 带宽账：音频上行 16k 双声道 b64 后 ≈87KB/s，921600 只剩 ~5% 余量；宿主缺省已同档——板/宿主共用 `rr_periph_proto::consts::RR3_BRIDGE_BAUD=1500000`，`RR3_HAL_PERIPH_BAUD` 或 recorder `--baud` 仅作降速实验覆盖），3.3V TTL（严禁 5V）。**引脚定案（2026-10-12 真板实锤）：GPIO16/17 一装 UART2 驱动即把 I2C0 打死（换序/前后装均复现），故改 18/19**；19 与未来点阵 VSPI 预留同脚，已记为技术债 |
| 5V 轨分压测点（方案A Q1/Q2） | GPIO34 ← 5V 轨经分压网络（5V→≤3.3V） · GND→单点共地 | ADC1_CH6（input-only 档）；分压比 **2:1 已回填**（`board.rs` 缺省常量；S07-A 合法标定表优先覆盖，启动横幅按生效值打印：分压 N:D + 双阈值 + armed 态）、阈值仍占位待标定。属观测面、**非必接线**——无合法标定表时**不武装**（`RAIL_GATE_ARMED=false` 无表缺省），只观测不拒动 |
| 板载 USB（cu.usbserial-<console>） | 烧录 + monitor | `cargo +esp run`，Ctrl+] 退出 |

## 供电档位（首选 → 整机；2026-10-13 裁定）

产品目标是**量产单板、少接外设**——测试阶段的供电方案按"零新增模块优先"排序：

- **现场档-甲（首选）**：**5V/3A 充电头直喂板载 5V 排针**（替代拓展坞/mac USB 取电）。
  零新增模块只换电源：板 + 双舵机峰值 ~2A，3A 头容量有余；拓展坞直供已实锤轨弱
  （BOD 复位循环根因链在案）。判据④现场档口径不变：动作期间 `resets=0 bod=0`。
- **现场档-乙（甲仍 BOD 时再上）**：同一充电头剪一根旧 USB 线**独立喂舵机**
  （红=5V / 黑=GND），**GND 与板子单点共地**——只多一根线，舵机电流不再流过板轨。
- **整机档（正式档）**：1S 锂电 + **1S 升压** UBEC（输出 5V/≥3A；输入须覆盖 3.0–4.2V
  ——**"Input 5-23V"档与 1S 不匹配勿用**，欠压无输出）。判据④正式档：堵转时舵机
  供电 ≥4.7V（万用表两点核）+ 动作期间 `resets=0 bod=0`。**量产形态 = 板载升压 IC
  焊在自家 PCB 上（如 IP5306/MT3608 级）**，UBEC 模块只属开发期——测试期用它攒的
  堵转电流/轨压数据直接喂量产板电源树选型。

## 批D 双麦接线（INMP441 ×2 @ I2S0，2026-10-13）

两麦 L/R 时隙复用共一条总线（一只占左时隙、一只占右时隙，其余三线并接）：

| INMP441 丝印 | 接 ESP32 | 说明 |
|---|---|---|
| VDD | 3V3 | 两麦都接（**禁 5V**） |
| GND | GND | 两麦都接 |
| SCK | GPIO4 | 两麦并接（BCLK 输出；**2026-10-20 迁移**，原 GPIO25） |
| WS | GPIO26 | 两麦并接（字时钟） |
| SD | GPIO27 | 两麦并接（数据输入） |
| L/R | 麦甲→GND / 麦乙→3V3 | **悬空 = 整麦高阻不输出**（排障实录） |

- ~~冒烟实测（2026-10-13）：实测 ~16.6kHz（配置 16k，I2S 时钟分频精度面，wav 头按实测写）；
  静音 rms 本底 ~34k/24bit，拍手+说话 rms 抬至 45–68k、peak 冲 123k——幅度响应实锤；
  L==R ≤1%（双通道独立）。peak 低位 0x…0FF 结构化触顶疑 1bit 时隙错位~~——**全部作废
  （2026-10-20）**：彼时 BCLK 从未输出，以上 rms/峰值/双通道独立性皆为浮空总线图案，
  「幅度响应」系说话气流/震动调制图案统计假象；16.6kHz 实测速率仍有效（I2S 外设
  确在跑，WS 桥证明）。
- **`rx_enable()` 必须显式调**（esp-idf-hal 0.44.1 i2s.rs L803：enable 后 BCLK/WS
  才输出；真板首烧 read() 永挂无 Err，根因即缺 enable——排障实录在案）。
- **GPIO25→GPIO4 迁移与验收定案（2026-10-20/21）**：原 GPIO25 装配下 10-13 起全部
  音频数据（冒烟 rms/校准值/增益标定/ILD/TDOA）均为**图案假阳性**（双通道冻结位指纹
  /L==R 逐位相同/取值种类钉死）。排障曲折在案：BCLK 桥测（25→27 与 4→27 均 dump 全
  FF/rms=1）曾误判「pad 损坏实锤」——**撤回：该判据对 BCLK 天生失明**（I2S RX 上升
  沿采样 SD，桥 BCLK 自采样恒捕捉跳变后高电平 → BCLK 活也全 FF，与浮空恒高不可区分；
  桥测法只对慢速信号有效——WS 桥 `01 00 00 00 FE FF FF FF` 图案仍成立）。根因定位
  rig 接触面（两根 SCK 叠插 GPIO25 单孔嫌疑/25 孔接触），迁 GPIO4 + 全线重插后
  **2026-10-21 验收过**：L==R 0-5%、说话帧 ZCR 低至 0.135、人耳听清唤醒词（说 N 遍
  听清 2 遍，底噪偏大待 b3c/增益面后续）。
  **判音频真伪判据（图案伪造不了；v2 含增益域重校）**：
  ① L==R 逐样本相同率 0-5%（图案 100% 或位级冻结相同）；
  ② ZCR 结构：静默帧 ZCR≈0.5（白噪底）、说话期出现 ZCR 0.13-0.35 帧（浊音低频）；
  ③ 取值种类按 MIC_GAIN 域重校——wav16 = raw/32，1s 窗 kinds 上限 ≈ 2×peak/8，
     判真看 kinds 随 rms/peak 同涨扩容（说话窗 kinds 200+ vs 静默 40-60），绝对值
     判据 >1000 仅适用无增益 raw 域口径；
  终判：人耳听感（afplay 放 wav）+ 唤醒词复述。详见 main.rs 装配注与排障记录。

## W4-1 I2S 功放接线（HENOPI-98357 V3.3 / I2S MONO AMP）

classic 用 `--features spk-tone` 烧录后应听到两声 440 Hz。模块丝印引脚
（以实物为准，逐脚核对）：`LRC / BCLK / DIN / GAIN / SD / GND / Vin`。

| 模块丝印 | 接 ESP32 classic | 说明 |
|---|---|---|
| Vin | 5V | 模块标 2.5–5.5V；8 Ω 3 W 峰值建议独立 5V/1A，与板共地 |
| GND | GND | 必须共地 |
| LRC | GPIO16 | 字时钟（WS） |
| BCLK | GPIO25 | 位时钟 |
| DIN | GPIO17 | 数据（ESP32 → 功放） |
| GAIN | 悬空 | 缺省 9 dB；接法按模块丝印表 |
| SD | 悬空或 3.3V | 使能；接 GND 为关断 |
| 扬声器 JST | 8 Ω 扬声器 | 模块已带 JST 座；**扬声器任一端不得接地** |

- 先断电接线，再上电；首次测试音量从低开始（GAIN 悬空）。
- 无声排查顺序：Vin/GND → SD 是否使能 → LRC/BCLK/DIN 是否与丝印一致 → 扬声器 JST。
- 固件入口：[`speaker.rs`](src/speaker.rs)；默认固件不编译该模块。

## W4-2 真实 PCM 播放（`--features tts`）

I2S1 常驻播放面：WAV（16 bit PCM）或裸 16 kHz PCM 入队播放；播放期自动置半双工门
（mic 停攒上行，防本板扬声器回授），结束/失败自动清门。

```bash
# 板载播放（管理令牌走 X-RR3-Token 头；body = WAV 或裸 s16le）
curl -X POST -H "X-RR3-Token: $TOKEN" --data-binary @say.wav http://<板IP>/api/board/play
```

- 只支持 16 kHz；单次 body ≤128 KB（≈4 s mono s16），超限 400。
- 播放队列 2 条，满即拒（`{"ok":false,"err":"播放队列满"}`——播放仍是异步完成）。
- 串口 `[spk] 播放完成 ... 误差=N%` 是"时长误差 ≤5%"验收判据；
  `/api/board/state` 增 `tts_gate` / `tts_played` / `tts_fail`。
- `tts` 与 `spk-tone` 互斥（同占 I2S1，编译期断言）；引脚同 W4-1 表。
- 采样率不符时显式失败（`[spk] 播放失败: 采样率非 16 kHz`），板侧不重采样。

## W4-2b 云 TTS（`--features tts`，隐含 `autonomy`）

板侧直连云 TTS：NVS 凭据 → HTTPS `/v1/audio/speech` → 本板播放（半双工门自动生效）。

```bash
# 1) 下发云配置（base = 服务基址，不含 /v1；key 只进 NVS，不回显）
curl -X POST http://<板IP>/api/board/cloud -H 'Content-Type: application/json' \
  -d '{"token":"'$TOKEN'","base":"https://api.example.com","model":"tts-1","voice":"alloy","key":"sk-..."}'
# 2) 朗读一句（异步入队；串口看 [cloud] 取数与 [spk] 播放行）
curl -X POST http://<板IP>/api/board/say -H 'Content-Type: application/json' \
  -d '{"token":"'$TOKEN'","text":"你好，我是洛克三号"}'
```

- 契约：只请求 `response_format=pcm`/16 kHz；8 s 超时、最多 2 次（429/5xx/传输失败重试）；
  MP3/AAC 显式失败，不引解码器。
- `key` 缺席＝保留旧值；写口与读口都不回显值（只打 `key=保留/更新`）。
- TLS 用 IDF `esp_http_client` + mbedTLS FULL 证书束（`sdkconfig.defaults`）；
  证书有效期校验依赖 SNTP——`[autonomy]` 对时失败时先修时间再试。
- 401/403 = 鉴权失败（查 key）；5xx 自动重试一次；TTS 响应上限 256 KB。
- `tts` 隐含 `autonomy`（SNTP/健康面），与 `spk-tone` 互斥。

## 自治健康面（W3-2b / W3-3）

烧 `--features autonomy` 后，`GET /api/board/health` 返回监督壳快照：

```bash
# 无 WiFi 凭据：板起 SoftAP（SSID=RR3-BOARD / 口令=rock3robot），先连该 WiFi
curl http://192.168.4.1/api/board/health
# 已配网：换成板在路由器网段的实际 IP
curl http://<实际板IP>/api/board/health
```

- `<板IP>` 是占位符，**不能原样敲**（zsh 会把 `<` 当输入重定向）。
- AP-only 无外网，SNTP 30 s 后报 `failed` 属预期；先配网再测 `synced`。
- W3-3 接线范围：`net` / `audio-in` / `motion` / `ui` 为**真心跳**（net 1 s、mic 每读批、
  motion/ui 运行面每轮 + SCAN 逐点）；`dialog`（W6）与 `audio-out`（W4-2）仍显式
  `degraded`，不是故障。`shell=off` 表示固件未开 `autonomy` 档。
- 已接线任务超时：串口打 `[autonomy] 心跳超时 task=...`，恢复打 `心跳恢复`；连续
  2 拍（≈400 ms）不恢复即整机复位。**从未起过的任务**（如 I2S 装配失败）留在
  `dead` 供观测，不触发重启环。

## 烧录与验收 runbook

1. **烧录**（板载口 1410）：`cd rock3-tools/firmware/esp32-periph-base && cargo +esp run`——monitor 见
   `[periph] surface=...` SURFACE 行 + RAM 采样两行 + `I2C 扫描应答: [... 3C ...] 在列 ✓`。
   （**离线构建**：IDF_PATH 已钉在 .cargo/config.toml [env]——esp-idf-sys build.rs 的
   managed 仓库 `git remote show origin` 联网探查在 github 不通时会炸构建，设 IDF_PATH
   走本地框架仓库 Custom 路径绕开，机制与验证法见该文件注释。）
2. **指令面**（CP2102 口 0001，stty 参数须与读写同 fd 生效——0.0.7 §9.4 ⑥ 实锤）：

   ```bash
   python3 -c "
   import serial, time
   s = serial.Serial('/dev/cu.usbserial-<cp2102>', 1500000, timeout=1)
   s.reset_input_buffer()
   for cmd in ['HELP', 'INFO', 'OLED HELLO ROCK3', 'FACE happy', 'PAN 60', 'PAN 120', 'PAN 90', 'TILT 98', 'SCAN']:
       s.write((cmd + '\n').encode()); time.sleep(1.2)
       print(cmd, '=>', s.read(2048).decode(errors='replace').strip())
   "
   ```

   先烧录后开指令面：烧录的 DTR/RTS 翻转会复位板子（0.0.7 实锤），指令面时序在烧录之后。

3. **验收判据**（全案 §4 批B 四件套）：
   - ① I2C 扫描 0x3C 应答：monitor 扫描表 0x3C 在列；
   - ② OLED 出字：`OLED <text>` 后目视内容与指令一致（另 `FONT` 指令打印 "ABC123"
     字模 hex 供人工比对护栏）；
   - ③ 舵机五点：`SCAN` 后两轴各自按**本轴行程**五等分点**串行**逐点目视一致、串口回读角度一致、
     无堵转抖振（pan 60/75/90/105/120、tilt 80/85/90/95/100；每点先 pan 到位驻留 600ms
     再 tilt 到位驻留 600ms——任一时刻只驱动一轴，削峰值电流；失败处置：堵转时供电轨输出须 ≥4.7V，仍异常单轴排除法）；
   - ④ 供电核验：**现场档-甲（首选）= 5V/3A 充电头直喂板载 5V 排针**，判据"表情与舵机
     动作期间 `resets=0 bod=0`"，接受"舵机不保持激磁"的代价（见"供电分时仲裁"节）；
     仍 BOD 再上现场档-乙（充电头线独立喂舵机）；正式档为舵机由 1S 升压 UBEC 5V 供电、
     单点共地（装配步目视 + 万用表堵转 ≥4.7V）——见"供电档位"节。

## 指令表（UART2 行协议，\n 结尾；批C 换能力帧时本面整体退役）

| 指令 | 效果 |
|---|---|
| `OLED <text>` | 全屏文字（≤64 字符，4 行 × 16px 中英文），整屏独占 |
| `FACE <id>` | 切表情（`idle`/`blink`/`talk`/`think`/`happy`/`listen`/`turn`/`sleepy`/`surprised`/`angry`/`sad`/`confused`/`focus`/`love`/`dizzy`/`scared`），进入表情模式并停文字屏 |
| `PAN <deg>` / `TILT <deg>` | 单轴逻辑角：pan 60–120（90 正中）；tilt -25–25（0=屏幕垂直，负值抬头、正值低头）；越程 ERR 点名，fail-closed |
| `SERVO <pan> <tilt>` | 双轴设定，**串行降级**：先 pan 到位 → 整定 200ms → 再 tilt（削峰值电流）；两轴均按 2°/20ms 缓速逼近 |
| `WANDER` / `WANDER STOP` | 开/停自主扫摆；开时两轴**错拍单动**（同拍只驱动一轴），端点=本轴行程边界 |
| `SCAN` | 两轴各自按本轴行程五等分点**串行**扫描（每点 pan→600ms→tilt→600ms，逐点回读）；控制面即刻 ack，逐点在运行面异步回包 |
| `RAIL` | 采一次 5V 轨压（方案A Q1 观测面）：控制面即刻 ack，运行面采一次经 outbox 异步回包 `RAIL rail=<mV> raw=<raw>`（真板分压测点接线后对拍标定用） |
| `AUDIO ON` / `AUDIO OFF` | 开/停双麦音频上行（批D③）：ON 后 mic 线每 2048 帧（128ms @16k）组一条 `rr3-sense/audio/pcm` Event 帧整帧发 UART2（1.5M 档；有界队列 4 深，满丢最旧，`INFO` 可见 `audio/seq/sent/drop/q`）；OFF 即停攒新片、余片发完 |
| `INFO` | 回读当前角度 / 限幅区间 / **5V 轨最近采样（rail/raw/tier/low_events）** / **音频上行（audio/seq/sent/drop/q）** / OLED 最近文本 / 堆水位 |
| `FONT` | "ABC123" 字模 hex 自检护栏 |
| `HELP` | 指令表 |

未知指令一律 `ERR`（不猜不拖）。

**开机默认**：先出 `idle` 表情再走姿态 **P090 T000**（物理 raw pan=114 / tilt=115，
逻辑 0° 屏幕垂直；水平 90° 正中；抬头/低头各 25°），队列序为"先表情上屏、后舵机动作"（可见性优先：
舵机启动是全板最大电流事件，万一 BOD 也要保住已出的表情）。UART2 链路劣化时这是
"看得见"的兜底。面板/HTTP/串口统一逻辑角口径；物理 raw 轴档仍以 `rock3-hardware/machines/axis/` 为唯一真值。

## Mac 实时数据演示（scripts/mac_monitor.py，批B 增量批）

OLED 4 行扩行（2→4）的指令面真件验证配套：Mac 侧 1Hz 采集 CPU 温度
（`osx-cpu-temp`）/内存占用（`memory_pressure -Q`）/IP（`ipconfig getifaddr`）/
系统时间，拼 63 字符一条 `OLED` 命令上屏（row3 角度行固件自管）：

```bash
brew install osx-cpu-temp && pip3 install pyserial
python3 scripts/mac_monitor.py /dev/cu.usbserial-<cp2102>   # CP2102 设备号以实际为准
```

开口帧同步已内置（open 后先发空行冲掉 boot 期 RX 毛刺残行——真板探针实锤：
首行指令会被噪声前缀污染回 `ERR unknown cmd`）。脚本为演示件，不进十步门禁
扫面（crate 目录整体在 ④/⑥ 排除清单内）。

## 音频上行收流（rock3-tools/probes/rr3-audio-rec，批D③ 判据①）

板面 `AUDIO ON` 起 `rr3-sense/audio/pcm` Event 分片流（2048 帧/片 = 128ms，s16le
双通道 b64），宿主 rr3-audio-rec 收流解码落 wav（**wav 头按实测采样率写**——板面
I2S 实际率 ~16.6kHz 与标称 16k 有差，按实测写回放音高才对）：

```bash
cd rock3-tools/probes/rr3-audio-rec && cargo run --release -- /dev/cu.usbserial-<cp2102> --secs 20
# 缺省 out=rr3-audio-<unix秒>.wav baud=1500000；拍手/说话后听感核对（判据①：
# 宿主录得双通道 wav 可回放），进度行可见 chunk/seq/gaps（gaps>0 = 板面背压丢片，
# 与板面 `INFO` 的 drop 互为对账）
```

先烧录后收流（同指令面纪律：烧录的 DTR/RTS 翻转会复位板子）；recorder 开口自带
1.2s settle + flush（复位 banner 净化后才发 `AUDIO ON`）。

## 现场注记（0.0.5 现场处置续批，2026-10-12 真板实测）

- **控制/运行分离已成**：boot SURFACE 行含 `planes=ctrl+runtime serial-servo`；`INFO`
  在运行面执行 `SCAN`（约 6s）期间仍即时应答（旧版在命令线程跑扫描是"卡顿"来源）。
- **OLED 表情不出的根因与修复（本批主交付）**：根因 = **舵机保持电流与 SSD1306 电荷泵
  抢同一 5V 轨**（见"供电分时仲裁"节）。修复 = 舵机让位 + I2C 强制重同步 + 亮度
  降级阶梯 + 整页重写。**真板复验（3 次 35–40s 采集）：`anim_fail=0 capsule_fail=0
  resets=0 bod=0`，boot 姿态 `姿态到位 pan=60 tilt=98（LEDC 回读 pan=60° tilt=98°）`**
  ——即"胶囊眼上屏"与"舵机转到指定角"两件事同时达成且板子不复位。
- **排查方法论（可复用）**：分辨"面板侧 vs 外设侧"要看三问——① 失败当下地址还 ACK
  吗；② 短命令笔与整页笔是否同命；③ 隔 1s 重走 `init` 能否救回。本批正是靠
  "逐轴掉 duty 试探"一步定死根因（掉 duty 后同一笔立刻 Ok）。
- **UART2 链路（0001）现场劣化**：Mac→板干净（命令被正确解析），但**板→Mac 回包前
  ~10 字节固定乱码**，且板子把自己的回包收进 RX（回 `ERR unknown cmd`，控制台见
  `收行失败: line too long`）——属**物理接线/线缆**问题（非固件）：需核查
  CP2102 TXD↔GPIO18 / RXD↔GPIO19 是否交叉、有无与 18 短接、共地是否可靠。
  判读回包时按需过滤前导乱码。以板载 1410 控制台日志为固件行为证据。
- **BOD 敞口**：板载 5V 直供下，舵机启动/整定偶发 `Brownout detector was triggered`
  （真板实录一次）。boot 已用"先表情后舵机"排序把可见性保住；处置首选**现场档-甲
  （5V/3A 充电头直供）**，仍 BOD 上现场档-乙（独立线喂舵机），见"供电档位"节。
