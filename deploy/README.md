# RR3 板侧固件烧录（发布制品）

**部署态口径（批47 + N-33 修订，见 [decisions §2](../../rock3-docs/docs-closed/process/decisions.md)）**：
classic 4MB 交付形态 = `safe` 档（装配单推导 `esp32,voice-local,face`：本地 VAD 唤醒 →
OLED 表情 + 舵机应答离线闭环；云认知经 UART2 桥交宿主），无 A/B 分区、升级线下重烧；
S3 16MB `full` 档 = 单板自治全链（`esp32s3,voice-local,face,playout,autonomy,cloud`），
分区表 `factory+ota_0+ota_1+spool`，支持宿主经 UART2 桥推送 OTA 与回滚。
每个芯片平台独立部署，没有主/副板；feature 集与分区表由装配单 `[enabled_slots]` 经
`rr3-codegen` 生成（`fw_plan.env`），构建/烧录/发布脚本只消费计划单点。

本说明随 tag release 资产与 ghcr OCI 制品
`ghcr.io/<owner>/rockrobot3-firmware:<tag>` 一同发布；制品由流水线构建，
本地不编译。

## 平台 × 入口 × 判据（到货即执行）

每个芯片平台独立部署，没有主/副板；下表只登记**脚本入口与判据**，实板做到了哪一步的
唯一落点是 [`rock3-docs/status.md`](../../rock3-docs/docs-closed/status.md)（敞口 6/10/11）。"实板状态"列里
"结构就绪"= 脚本与文档可在仓内复跑，**未在实板执行过**。

| 平台 | 承载档 | 制品 | 入口 | 验收判据 |
|---|---|---|---|---|
| ESP32 classic（xtensa LX6） | rtos 轻承载（safe 离线闭环） | `rr3-esp32-safe-merged.bin`（4MB 整片）或 ELF + bootloader + `rr3-partitions-classic.csv`（factory 0x3F0000，无 spool） | 整片：`esptool.py --chip esp32 write_flash 0x0 rr3-esp32-safe-merged.bin`；单件：`flash-artifact.sh <elf> --bootloader <bin>` | 串口 115200 前两行 `surface=` 与 `console=uart0@<baud> secondary=none`（采集用 `console-log.py`，先清 DTR/RTS）；本地 VAD 唤醒后 OLED 表情/舵机应答 + `[dialog] 本地闭环` 机制行 |
| ESP32-S3（N16R8） | rtos 轻承载（单板全链） | `rr3-esp32s3-full-merged.bin`（16MB）或 ELF + bootloader + `rr3-partitions-s3.csv`（factory+ota_0+ota_1+spool） | 同上，`--chip esp32s3` | 同上，另有 `[spool]` 周期行；full 档缺 WiFi/API key 会显式点名；OTA 双槽可经 UART2 桥推送升级与回滚 |
| 瑞芯微 RK3566（Radxa ZERO 3）· Buildroot 实验轨 | host 全承载（实验轨，未真板） | `rock3-zero3.img`（`buildroot.yml` 全量构建产出） | 按 [`flash-maskrom.md`](../../rock3-base/os/buildroot/board/radxa-zero3/flash-maskrom.md) 走 maskrom（idbloader 32K / itb 6M / boot.vfat 16M） | 串口出 shell；分区标签 `rr_a`/`rr_b`/`rr_factory`/`rr_staging`/`rr_data` 与 `genimage.cfg` 一致 |
| 瑞芯微 RK3566 · distro 快路轨 | host 全承载 | 版本化 bundle：tag 时 `publish.yml` 出 `rockrobot3-distro-<ver>-aarch64.tar.gz`（release 资产 + `ghcr.io/<owner>/rockrobot3-distro:<tag>`），本机可用 `pack-bundle.sh` 现打 | `sudo bash rock3-tools/deploy/install-bundle.sh <bundle.tar.gz>` | `verify-board-config.sh` 装机面漂移门 + `rr3-ctl status` 六模块 running |
| 英特尔 / AMD（x86_64） | host 全承载 | `ghcr.io/<owner>/rockrobot3:<tag>-amd64`（含 provenance/SBOM） | `docker run` 该镜像，或 bundle 装机 | `image-smoke.sh file` + `image-smoke.sh run`（六模块真起、零拒绝）——流水线每次发布实跑 |
| 进迭时空（SpacemiT K1/K3，riscv64） | cognition 演练档（4 格；真板未到） | `ghcr.io/<owner>/rockrobot3:<tag>-riscv64` | `bash rock3-tools/deploy/build-riscv-image.sh --push` | 镜像冒烟（`image-smoke.sh` 两段）验证 distro 六模块镜像形状；板级装配单 `spacemit-k1/k3.toml` 只启用 cognition 四格演练档，不虚报末梢/全承载；`platforms.yml` 的 `riscv-image` 腿每次 push 复跑 |
| 树莓派 4B（aarch64）· 参考真板 | host 全承载 | deb / bundle | `pack-arm64.sh`（交叉）或 `build-onboard.sh`（板上原生构建音频件） | 六模块全 running、`denied_publish = 0`、整机重启自愈（0.0.6 真板已验） |

**各自第一个失败点**（按这个顺序查，别从代码开始）：

- **ESP32 任何档**：串口无 banner → 先查 USB 线与 DTR/RTS（裸 `cat` 会把芯片按在复位态，
  表现为"ROM 日志后全噪声"）；能读 ROM 读不到 `surface=` → 波特率或烧录档不匹配；烧录即
  失败 → 先确认分区表与芯片匹配：classic 表含 `factory` 且无 `spool`，S3 表含
  `factory/ota_0/ota_1/spool`（脚本 fail-closed 会先拒）。
- **RK3566 maskrom**：工具认不到设备 → 查 USB OTG 口、`rkdeveloptool ld` 与板子是否真在
  maskrom（按住 recovery 上电）；镜像写入成功但无 shell → 先对串口 1500000 8N1 与
  `extlinux.conf` 的 console 参数。
- **x86_64 / riscv64 镜像**：`docker run` 起不来 → 先看 `image-smoke.sh file` 是否过（装机树
  与可执行面），再看 `run` 段（六模块注册与拒绝计数）。



### S3 full OTA 推送（N-33，UART2 桥）

S3 16MB 分区表含 `factory + ota_0 + ota_1 + spool`，升级不再线下重烧：宿主经
UART2 桥（板侧 GPIO41/42，默认 1.5 Mbps）用 `rr3-flash ota-push` 把 app 镜像
推到下一 OTA 槽并切槽复位；新镜像首次启动为 PENDING_VERIFY，板侧装配通过后
标记有效，若启动失败则 bootloader 自动回滚到上一槽。

```bash
# 1) 从发布 ELF 生成 app-only 镜像（OTA 只收 app，不传整片 merged 镜像）
espflash save-image --chip esp32s3 rr3-periph-base-esp32s3-full-dev.elf app.bin
# 2) 预检（不触串口：校验长度/分片/CRC32）
rr3-flash ota-push --image app.bin --check-only --json
# 3) 经 UART2 桥推送：BEGIN → DATA 分片（≤256B/片，丢 ACK 自动重发幂等）→ END 切槽 → REBOOT
rr3-flash ota-push --image app.bin --port /dev/ttyUSB1 --baud 1500000 --json
```

板侧日志：`[ota] BEGIN/END/REBOOT`、`[ota] 运行分区 ota_N 待验证 → 标记有效（取消回滚）`；
宿主 `ota-push` 失败会点名板侧 `ERR` 原文并尽力 `OTA ABORT` 清理会话。
宿主侧演练：`cargo test -p rr3-flash ota_` 用假板复用共享接收状态机（含 PTY 串口
端到端链路、丢 ACK 重发、CRC/序号拒收）验证推送全链；真板串口验证按门 ⑧ 待实板背书。

## 旧脚本 → rr3-flash 映射（S42-5）

旧入口保留一版，能力逐项登记在 [`legacy-flash-map.toml`](../../rock3-contracts/deploy/legacy-flash-map.toml)，
统一新入口为 `rr3-flash`（`targets/verify/plan/flash/block` 与 `verify-boot`）；发布清单由 `image-manifest-gen.py` 生成并签名（Ed25519，`rr3-flash verify` 自复验）；`publish.yml` 的 firmware 腿产出 ESP32 双目标清单，distro-bundle 腿对同一 aarch64 distro 包产出 `rk3566`、`pi4b` 与 `host-distro` 三份清单并随 OCI 推送；build-riscv64 腿在 tag 窗另出 riscv64 版本化部署包（A10 契约断言）并对同一包产出 `k1`、`k3` 清单，推 `rockrobot3-distro:<tag>-riscv64`（不可变标签 + keyless 签名）。旧脚本头部均带
`legacy-map:` 标头；新能力只进 `rr3-flash`，S49 对表确认保留的旧入口登记为 `legacy-retained`
并写明 `reason`/`retire_when`，由 `ci/platform/flash-legacy-check.sh` 校验状态收口与发布清单标记词形一致。

| 旧脚本 | 新入口 | 状态 |
|---|---|---|
| `flash-esp32.sh` | `rr3-flash plan/flash --target esp32-classic/esp32-s3` | legacy-retained（构建/appdesc 三查待 S43-1） |
| `flash-artifact.sh` | `rr3-flash plan/flash --mode app-only/full` | legacy-retained（espflash 发布件单件路径；待签名清单统一） |
| `image-esp32.sh` | 发布流水线 + `image-manifest-gen.py` + `rr3-flash verify/plan` | mapped |
| `boot-verify.sh` | `rr3-flash verify-boot --port --report` | legacy-retained（拓扑判据/词形自检；公共标记已对齐清单） |
| `fw-set.sh` | 发布流水线 → `image-manifest-gen.py` → `image-manifest.toml` + 签名 | mapped |

## 两条烧录链的现状（0.0.8 发布点，2026-11-27 批70 对表）

只登记**做到哪一步**与**命令从哪来**；实况的唯一落点仍是
[`rock3-docs/status.md`](../../rock3-docs/docs-closed/status.md)（敞口 6/10/11），本节不复述进度。

| 链 | 已跑（可回查的证据） | 待实板 | 命令来源 |
|---|---|---|---|
| ESP32 基本功能档（classic `safe`） | 烧录链本身跑过：S3 首烧（`espflash flash`，三平台验证计划 §6.6，见闭源 0.0.8 唯一任务方案）；classic 真板复烧后 60s 零复位（[证据 0014](../../rock3-docs/docs-closed/evidence/实测/0014.md)）；S3 侧此后 0018/0019/0021/0022 四份真板复验 | classic **safe 整片**（`rr3-esp32-safe-merged.bin`）单条命令的产线式实烧回执；S3 外设接线后的复验 | `rock3-tools/deploy/image-esp32.sh` 装配整片 → `esptool.py write_flash 0x0`；单件走 `rock3-tools/deploy/flash-artifact.sh`（校验 sha 后烧，按芯片校验分区标签：classic 无 spool / S3 含 OTA 双槽与 spool） |
| RK3566 maskrom（Buildroot 实验轨） | 构建面全绿：全量 make + 六分区/内容断言（run `44035094772`，详见 status 能力表"Buildroot OS 层"行）；操作序文档在册 | **全链未跑**：目标板 Radxa ZERO 3 未采购，`rkdeveloptool` 实烧与串口出 shell 均未发生 | [`flash-maskrom.md`](../../rock3-base/os/buildroot/board/radxa-zero3/flash-maskrom.md)（idbloader 32K / itb 6M / boot.vfat 16M）+ `buildroot.yml` 的 image job 产物 |

## 版本化部署包契约（A10，主机档）

发行版快路轨的部署包不是"随便打个 tar"：`pack-bundle.sh` 出包、`install-bundle.sh` 装机，
两边靠下面**三条**对齐（此前只写在两个脚本的注释里，仓内没有第二处可查——2026-11-27 批96 立此节）：
统一入口 `rr3-flash install-distro --target host-distro --bundle <bundle.tar.gz> [--check-only] [--yes]`
包装 `install-bundle.sh` 的预检/原子换树/失败回滚，写装机树默认要求 `--yes`；旧脚本仍可直接调用。

| 契约 | 规则 | 违约后果 |
|---|---|---|
| 包顶层目录名 | `rockrobot3-<commit>`（commit 取产物对应提交，不是 tag 或日期） | 装机侧按 `cut -d/ -f1` 取顶层，名字不合 → `非 A10 版本化包` 当场拒 |
| `BUNDLE_VERSION` | **必在包顶层**，键固定为 `commit=` / `built_at=` / `target=` / `components=` / `natives=`（natives 可为空） | 缺文件或不认识的行 = 不是本仓出的包；装机前先核存在性 |
| 安装序 | 停 rrd 前先做包结构预检（必需件 + 每模块 `module.toml`/bin，缺件即拒、不停机）→ 停 rrd → 新树落 `<parent>/.rockrobot3-new.*` → 换树（old→prev、stage→root）→ 换二进制 → 启动探针；失败按 `rollback()` 回旧树**并回旧二进制** | 只回树不回二进制会留下"旧树 + 新 `rrd`"（2026-11-09 真板实测过） |

实现单点：[`pack-bundle.sh`](pack-bundle.sh) 的 BUNDLE_VERSION 段、[`install-bundle.sh`](install-bundle.sh)
的顶层校验与 `rollback()`；改任一侧都要同批改本节。成功行带四段用时（停机 /
换树 / 二进制 / 启动探针），回滚行带本次尝试总用时；真板排障先读这一行。包内模块集 = 仓内
`rock3-modules/rr3-*/module.toml` 全集减 brain（musl 交叉无 C 工具链，归板上原生构建），
出包与契约断言同源在 [`ci/lib/runtime-members.sh`](../../ci/lib/runtime-members.sh)，
新增模块自动进包/进断言。

**预检干跑（`--check-only`，批1186）**：`sudo bash install-bundle.sh --check-only <bundle.tar.gz>`
只跑 ① 那套校验（A10 结构 / 必需件 / 每模块 `module.toml`+bin / unit 的 `--profile`
在包内）即止，**不停 rrd、不动装机树**，成功时打印 `PASS 预检通过…` 与
`check-only：未停 rrd、未动装机树`。产线与现场先核实下载件再决定换树：去掉
`--check-only` 重跑同一条命令即可，参数面完全一致。反面同等重要——校验失败一律在
**任何副作用之前**拒掉（校验段整体前移到 stage 创建与停服之前），所以"验不过"不会
留下停机窗口。

**前置（base 层）**：本包是 A10 更新/重装 payload，**不含也不装 systemd unit**——
`install-bundle.sh` 从已装 `rrd.service` 读 `--socket`/`--profile` 开关。干净机首装必须
先走 deb（unit 随 deb 落位）；bundle-only 干净机上漂移门报 unit `MISS` 是如实提示，
不是误报。

**装机正例（2026-11-27 批217/218）**：成功换树与失败回滚两条路径由集成面 `install-smoke`
作业每拍执行——带 systemd 的 runner 上真装 deb、由 unit 拉起 rrd（sim 探测档），再以
真 unit 跑 `install-bundle.sh` 正例（六模块 running）、换树后跑
`verify-board-config.sh --local` 判装机面与仓内逐字节一致（bundle 零改写；再改一件
config 验 DRIFT 点名并还原），最后以坏 `rrd` 包验回滚。判据体在
[`ci/platform/install-smoke.sh`](../../ci/platform/install-smoke.sh)；
`/etc` 部署副本与 unit drop-in 只承担 CI 的 sim 环境，不进包、不改仓。三段时延（boot /
换树窗口 / 回滚恢复）以 notice 回传并带**上限判据**（批265：boot/换树各 10000ms、
回滚 15000ms，超限即红并打印实测/上限；上限按四拍实测留 3-5 倍余量，基线数值见
[status 敞口 29](../../rock3-docs/docs-closed/status.md)）。

**发布面（2026-11-27 批174）**：打 `v*` 标签时 `publish.yml` 的 `distro-bundle` 腿用同一
`pack-bundle.sh` 出包、过 `ci/platform/bundle-contract.sh` 的 A10 断言，随 release
出 `rockrobot3-distro-<ver>-aarch64.tar.gz`、`image-manifest-{rk3566,pi4b,host-distro}.toml`
与 `distro-sha256.txt`，并以 oras 推
`ghcr.io/<owner>/rockrobot3-distro:<tag>`（不可变标签 + keyless 签名）；tag 窗同时由
`build-riscv64` 腿出 riscv64 版本化部署包与 `image-manifest-{k1,k3}.toml`，推
`rockrobot3-distro:<tag>-riscv64`；日常推送由
platforms 的 aarch64 腿跑同一条构建/断言，不回退到手工出包。

### Pi 4B 工厂整盘镜像：`image-pi4b.sh`（S45 / P-13）

```bash
# 1) 先出供给文件（首启五字段）
rr3-flash provision --target pi4b --sku pi4b-solo --sn SN0001 --channel factory \
  --profile pi4b-solo --out /tmp/rr3-provision.toml --json
# 2) 锁定基础镜像 digest 后构建（输出/清单不得落仓；key 为 0600 的 32B 种子）
bash rock3-tools/deploy/image-pi4b.sh \
  --base /path/raspberry-pi-os-lite-bookworm-64.img.xz \
  --base-digest sha256:<基础镜像 sha256> \
  --provision /tmp/rr3-provision.toml \
  --out /tmp/factory/rockrobot3-pi4b.img.xz \
  --sign-key /run/keys/rr3-manifest.seed.hex \
  --rr3-flash /tmp/rr3-build/release/rr3-flash
```

流程：校验基础镜像 digest → 解压（`.xz` 自动）→ `rr3-flash provision-image` 写
`/boot/firmware/rr3-provision.toml` 并回读 → xz 压缩 → `image-manifest-gen.py` 生成
同目录 `image-manifest-pi4b.toml` 并签名 → `rr3-flash verify` 自复验。digest 不符退出 3
且零输出；注入回读失败退出 4；缺参数退出 2。容器冒烟见 `ci/platform/pi-image-smoke.sh`
（`distro-smoke.sh` ③-d，合成 MBR+FAT16 基础盘走全链）。

### 装机后核验：`verify-board-config.sh`

装机树与仓内真值逐文件 sha256 判等，**覆盖六类**：模块 config（含 esp32/pi4b 档）、
`rock3-profiles/<name>.toml`、契约四册与平台事实表（`rock3-contracts/*.toml`，平台册按档位
`[platform].chip` 选一）、systemd unit（口径忽略 `ExecStart=` 行）、
`boards/<profile>/etc/**`、`rock3-hardware/machines/<machine>.toml` 与
`rock3-hardware/machines/axis/<machine>-*.toml`（rrd 装载直接消费，漂了即拒 boot）。
缺件与内容不同同权计漂移。

```bash
# 本机装机树 / 远端板卡二选一；--profile 只比该机型（缺省扫全部档）
bash rock3-tools/deploy/verify-board-config.sh --repo . --local /usr/lib/rockrobot3 --profile pi4b-solo
bash rock3-tools/deploy/verify-board-config.sh --repo . --remote <user@host> --profile pi4b-solo
# 工具自检（gate ⑥b 同款；例数与范围以 --self-test 输出为准）
bash rock3-tools/deploy/verify-board-config.sh --self-test
```

退出码：`0` 全等 / `1` 有漂移或缺件 / `2` 用法错、档位面不自洽（装配单/芯片/平台册对不上）或远端不可达（未定）/ `3` self-test 失败。

### 部署脚本负例自检（0.0.8 整改）

以下自检均可机跑、零真板依赖；覆盖参数缺失/非法值/缺件/权限契约的稳定退出码与点名词：

```bash
bash rock3-tools/deploy/ota-bundle.sh --self-test       # 0644/0640 拒并点名 chmod 600；0600 过权限门
bash rock3-tools/deploy/fw-set.sh --self-test           # 用法错 rc=2；缺件/坏 magic rc=1；正例七件
python3 rock3-tools/deploy/console-log.py --self-test   # 波特率/秒数/串口缺失稳定拒绝
bash rock3-tools/deploy/audio-rec.sh --self-test        # 用法错 rc=2；前置失败 rc=1；--dry-run 正例
bash rock3-tools/deploy/image-esp32.sh --self-test      # chip/flash/elf 缺失或非法均点名 rc=1
```

`ota-bundle.sh` 现执法头注的私钥种子权限契约：Unix 权限须 group/other 全零（GNU/BSD
`stat` 双族兼容），否则在调用 `rr3-ota-ctl` 前以 `须 chmod 600 <key>` 拒绝；CI 用
`umask 077` 生成的 0600 种子保持正例通过。

## 制品 tag 与 `VERSION` 对表

**版本唯一真源是仓根 `VERSION`（现为 `0.0.8`）**，tag 与它同名且只打在 release 提交上；
判据单点在 `ci/lib/release-tag.sh`（`publish.yml` 每个发布 job 的第一件就是调它，
不同源或非 release 提交即红；自检在 gate 的 scripts job）。
仓内 tag 只保留 **`v0.0.8`** 一个发布点，历史上的高号 tag 一律归档为
`archive/v0.0.x/<tag>`（只作回溯，不构成发布承诺）。

| 流水线 | 制品 | tag 形状 | 触发 |
|---|---|---|---|
| `publish.yml` | 运行镜像（rrd + 六模块 + rr3-ctl + 契约/装配单） | 现行发布面新包 `ghcr.io/<owner>/rock3:<tag>-amd64` · `-arm64` · `-riscv64`，合并清单 `<tag>`；`latest` 只跟 `vX.Y.Z` 且与 `VERSION` 同源（`v0.0.8` 历史镜像仍住旧包 `rockrobot3`） | `v*` tag、`main`（edge）、手动 |
| `publish.yml`（固件腿） | ESP32 固件包（整片 + ELF + bootloader + 分区表 + sha256） | `ghcr.io/<owner>/rockrobot3-firmware:<tag>`（`oras pull` 拉取） | 同上 |
| `buildroot.yml` | Buildroot 全量镜像 / OTA 包 | `rockrobot3-buildroot:v<VER>` · `rockrobot3-ota:v<VER>`（`VER` 取自 `VERSION`） | 提交触发（`[buildroot-full]`）与 tag |

**载体脚本失败归因约定（2026-11-28 批307，批315 扩齐）**：凡是 `set -e` 的部署/打包/烧录/维护窗脚本，都在顶部装 ERR trap 点名失败命令与行号（可选带上下文，如产物/串口/输出路径）；`install-bundle` / `pack-bundle` / `pack-arm64` / `ota-bundle` / `build-riscv-image` / `stage-image` / `image-smoke` / `flash-artifact` / `flash-esp32` / `image-esp32` / `fw-set` / `audio-rec` / `build-onboard` 全部在位，前缀沿用各脚本既有的 `FAIL` / `ERROR` 口径。巡检器 `verify-board-config` 不套：它以非零退出码表达"有漂移"，属判据而非意外。卡住时先看 `…意外退出：…` 这一行，不用靠猜。

**运行镜像包名（2026-12-19 S17 裁定）**：新包 `ghcr.io/<owner>/rock3` 为现行发布面
（当前 `edge*`，后续正式 `v*` 落此包）；旧包 `ghcr.io/<owner>/rockrobot3` 保留为
`v0.0.8` 历史发布面与过渡只读面（不静默删包、`v0.0.8` 不重复推新包）。消费方按版本拉取：
`v0.0.8` 用 `ghcr.io/<owner>/rockrobot3:v0.0.8`，后续版本用 `ghcr.io/<owner>/rock3:<tag>`；
firmware / OTA / buildroot / distro 包名仍为 `rockrobot3-*`。`release-verify.sh` 按新包
优先、旧包兜底解析，无需改判据。

**开发分支不产出制品**：`dev/*` 推送只跑门禁与各平台验证腿，发布面只认 tag 与 `main`。
所以"`VERSION = 0.0.8` + tag `v0.0.8`"这一对成立时才有 `:v0.0.8` 系列制品；
制品是否在库以 ghcr 包页为准，本仓不复制制品状态。

**归档线制品（2026-11-28 批281）**：固件仓里可见 `v0.0.17`…`v0.0.23` 等 tag——它们属于已归档的 `archive/v0.0.x/*` 版本线，版本号高于当前 `0.0.8` 是历史编号重置，**不代表更新**，也不随当前线发布。选版本以镜像仓 tag 与 release 页为准（`release-verify --tag auto` 亦只取镜像仓）；当前线只有 `v0.0.8`，distro 尚未首发。

## 资产

| 文件 | 说明 |
|---|---|
| `rr3-periph-base-esp32-safe-dev.elf` | ESP32 classic safe 档（计划 feature：`esp32,voice-local,face`：外设底座 + 本地语音闭环 + OLED 表情，不含云/播放） |
| `rr3-periph-base-esp32s3-full-dev.elf` | ESP32-S3 full 档（计划 feature：`esp32s3,voice-local,face,playout,autonomy,cloud`：全链） |
| `rr3-esp32-safe-merged.bin` | **classic 整片镜像（4 MB）**：bootloader + 分区表 + app，直烧 `0x0` |
| `rr3-esp32s3-full-merged.bin` | **S3 整片镜像（16 MB）**：同上 |
| `rr3-bootloader-esp32-dev.bin` | classic bootloader，与 app 同一 IDF v5.2.2 构建树 |
| `rr3-bootloader-esp32s3-dev.bin` | S3 bootloader，同上 |
| `rr3-partitions-classic.csv` | classic 4MB 分区表（factory 0x3F0000，无 spool） |
| `rr3-partitions-s3.csv` | S3 16MB 分区表（factory 3MB + ota_0 5MB + ota_1 5MB + spool 1MB） |
| `firmware-sha256.txt` | 全文件 sha256 |

拉取：`oras pull ghcr.io/<owner>/rockrobot3-firmware:<tag>`（或从 release 资产直接下载）。
`-dev` 表示构建期 `RR3_ALLOW_DEV_ADMIN_TOKEN=1`（公开缺省管理令牌），
不冒充生产凭据。

## 烧录（推荐：仓内脚本，校验后烧）

```bash
bash rock3-tools/deploy/flash-artifact.sh ./rr3-periph-base-esp32-safe-dev.elf \
  --bootloader ./rr3-bootloader-esp32-dev.bin --monitor

bash rock3-tools/deploy/flash-artifact.sh ./rr3-periph-base-esp32s3-full-dev.elf \
  --chip esp32s3 --bootloader ./rr3-bootloader-esp32s3-dev.bin
```

## 烧后自证（boot-verify.sh，#28）

烧录不是终点——上电后 boot 面是否真按判据起来，由 `boot-verify.sh` 打分
（fail-closed：判分不过 rc=1）。两种用法：

```bash
# 自动（烧录链尾）：--verify 烧完即抓即判（需 --port，与 --monitor 互斥）
bash rock3-tools/deploy/flash-artifact.sh ./rr3-periph-base-esp32s3-full-dev.elf \
  --chip esp32s3 --bootloader ./rr3-bootloader-esp32s3-dev.bin \
  --port /dev/ttyACM0 --verify

# 手动（独立复验/产线抽检）：抓 15s 串口再判（--seconds 可调）
bash rock3-tools/deploy/boot-verify.sh --port /dev/ttyACM0 --chip esp32s3
```

判据：boot 横幅（`surface=esp-rs-std`）＋ 芯片点名与 `--chip` 一致 ＋
最终就绪行（`[periph] boot stage=ready`，全装配完成且此前无 halt）＋
控制面 READY（`READY periph-base`）＋ 失败面零命中（无 `启动失败`/`显式停机` 行）。**READY 按拓扑裁定**：
surface 行 `cmd=uart2@…` = 命令面独占 UART2，console（UART0）抓取拓扑够
不到——记 SKIP 并点名复核路径（不计判分；裸核心板实测形态），`cmd=uart0`
同口时计入判分、缺席即红。启动失败行（`[periph] 启动失败：…`）同样
fail-closed 判红。抓取走 `console-log.py`（raw 8N1 + 清 DTR/RTS），复位由
espflash 的 DTR hard-reset 补——独立复验不接烧录链也能重打 boot 横幅。
抓取零字节/判分不过均 rc=1（非零退出 = 板没起来，不是工具坏了）。

跨平台统一入口 `rr3-flash verify-boot --target <id> --artifact <image-manifest.toml> --port <dev>`
的串口波特率默认取契约目标 `verify_baud`（RK3566 1500000，其余 115200），可用 `--baud <n>`
显式覆盖；发布清单 `[verify]` 标记与上述判据同源（横幅/芯片/失败面）。

块设备（Pi/K1/K3）与 RK3566 maskrom 整盘烧录只接受清单 `kind=merged` 的磁盘镜像；
`distro-bundle` 发布包走安装路径，禁止写入设备——非镜像制品 fail-closed 拒绝且零调用设备工具。

## 整片直烧（basic 功能交付态，推荐产线/无工具链机器）

整片镜像已含 bootloader、分区表与 app，**一条命令即可**（`esptool`）：

```bash
esptool.py --chip esp32   write_flash 0x0 rr3-esp32-safe-merged.bin
esptool.py --chip esp32s3 write_flash 0x0 rr3-esp32s3-full-merged.bin
```

写入后按 §验收 读串口自证。镜像由 `rock3-tools/deploy/image-esp32.sh` 装配，
流水线每次推送都跑同一脚本（三点 magic + 整片尺寸 fail-closed）；
分区表按芯片取 `rr3-partitions-classic.csv` / `rr3-partitions-s3.csv`（`fw_plan.env` 单点），`nvs` 不落在整片覆盖之外时保留凭据
（整片写入会覆盖 nvs——需保留 WiFi 时改用上面的单件烧录）。

## 裸 espflash（不经脚本时三件必须显式给）

```bash
espflash flash --chip esp32 \
  --bootloader rr3-bootloader-esp32-dev.bin \
  --partition-table rr3-partitions-classic.csv \
  rr3-periph-base-esp32-safe-dev.elf
```

## 为什么不能只给 ELF

- ESP-IDF ELF 只含 app 镜像，**不含** bootloader 与分区表。espflash 未给
  `--bootloader` 时用其自带引导镜像，IDF 版本与 app 不保证一致；本包随带同版
  bootloader，就是为了消掉这个错配。
- 未给 `--partition-table` 时 espflash 从当前目录猜 CSV。classic 表无 `spool`、
  S3 表必须含 `factory/ota_0/ota_1/spool`——按芯片用对应表（脚本会 fail-closed 拒烧）。
- `nvs` 区（0x9000/0x6000）不在擦除范围，WiFi 凭据保留。

## 验收（串口 115200）

- **采集方式**：仓内 `rock3-tools/deploy/console-log.py`（raw 8N1，打开后**显式清
  DTR/RTS**）。不要用裸 `cat`/`stty`——打开 CH340 时 DTR/RTS 常停在置位态，
  芯片被按在复位/下载态，表现为"ROM 日志可读、随后全是噪声"，极易误判成
  固件控制台配错。自实现时同样必须先清两线再收流。
- boot 横幅前两行自证：`surface=...` 与 `console=uart0@<baud> secondary=none`
  ——能读到这两行，说明日志口与终端波特率都正确。
- 其余：boot 横幅点名芯片与 PSRAM；`[mem]` 给堆账，`[mic]` 给采样率（周期
  诊断行 10s 一行），full 档另有 `[spool]` 行。
- safe 档不连云；full 档需 NVS 已有 WiFi 与 API key，缺则显式点名。
