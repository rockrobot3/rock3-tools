# ci —— `check.sh`：规约检查的唯一入口

本地与 CI 跑**同一条命令**，避免"CI 绿本地红"的两套逻辑：

    bash rock3-tools/ci/check.sh

本脚本是**伞仓**判据：按 `rock3.toml` 定位伞仓根（`ROCK3_ROOT` 优先，其次从脚本
目录向上找清单），找不到清单即拒绝执行。`rock3-tools/` 已拆为独立叶子仓，叶子自检用
`ci/leaf-check.sh`，不经本文件。

**目录地图（2026-11-25 分层）**：根目录只留入口与本文，其余按职责归四层——
新件按这张表落位，不再往根目录平铺。

| 目录 | 放什么 | 件 |
|---|---|---|
| 根 | 入口 | `check.sh`（伞仓规约门）、`leaf-check.sh`（tools 叶子自检）、`ci-status.sh`（漂红巡检）、本文 |
| `steps/` | `check.sh` 的步骤体，由入口显式 source | `<门号>.sh` |
| `lib/` | 公共件与巡检专用件 | `skip.sh`、`cargo-artifact.sh`、`cargo-net.sh`、`fetch.sh`、`log-digest.sh`、`release-tag.sh`、`runtime-members.sh`、`esp-env.sh`（esp 门公共件：前置四查＋panic 形态能力探测、镜像与 venv 兼容、clippy、`RR3_ESP_MIRROR`/`RR3_ESP_TEST_RF` 常量、`rr3_esp_cargo`/`rr3_esp_build`/`rr3_esp_test_build`/`rr3_esp_release`/`rr3_esp_image` 五个判据档，批696 收敛两门复制体）、`check_lib.sh`（check.sh 通用助手：PASS/FAIL/注解/测试门/lang，批593）；巡检十七件 `ci_verdict.py`（CLI 命令面：子命令分发与取数适配）/ `ci_runs.py`（runs 面判据，批594 拆分）/ `ci_jobs.py`（作业面判据：红作业/分类/五芯片腿/注解根因，批575/588）/ `ci_sched.py`（周程）/ `ci_release.py`（发布面：标签触发 run 的结论，批571）/ `ci_busy.py`（卡点：未收口腿的时长与在跑步骤，批572）/ `ci_cache.py`（缓存预算：分族占用/最旧项/90% 告警线，批694）/ `ci_fetch.sh`（取数）/ `ci_status_notes.sh`（渲染族：作业级点名、注解根因、五芯片覆盖与卡点渲染，批547/572/588）/ `ci_status_aux.sh`（辅助判据编排：卡点/周程/发布面与合流，批575 拆分）/ `ci_status_remote.sh`（远端面：推送状态与三远端一致性，批569 拆分）/ `ci_status_flow.sh`（取数/收口助手：补取记忆、文档面与 workflow 触发面、覆盖缺口、异常退出映射，批603 拆分）/ `ci_selftest.sh`（自检入口与通用件）/ `ci_selftest_assert.sh`（自检通用断言助手：退出码/输出断言与打印，批604 拆分）/ `ci_selftest_cover.sh`（本地头覆盖域自检，批546 拆分）/ `ci_selftest_fetch.sh`（取数域自检，批564 拆分）/ `ci_selftest_stuck.sh`（卡点域自检，批572 拆分）/ `ci_selftest_ann.sh`（注解域自检，批588 拆分）；发布面齐套 `release-verify.sh`（总账）/ `release-verify.selftest.sh` / `release-verify.fixture.py`（见下文专节） |
| `audit/` | 静态审计与自检（Python，同目录平铺 import） | 度量 `metrics*.py`；流水线 `workflows_audit*.py` / `workflow_*.py`（锚定数据 `workflow_catalog.py`，批582 下沉）；镜像面 `image_scope.py`；两轨对表 `two_track.py`；发布面 `release_sets*.py`（批584 拆分）；基线 `baselines_audit.py`；门清单 `gate_steps_audit.py`；锁内 I/O `lockio_audit.py`；unsafe `unsafe_audit.py`；仓面 `include_paths.py` / `path_scan.py` / `md_prose.py` / `commit_msg_audit.py`；依赖键 `cargo_deps.py`；稳态 `ci_steady.py` |
| `baseline/` | 棘轮基线数据（只降不升） | `gate-*-baseline.txt`、`gate_steps.txt`、`metrics-baseline.json`、`unsafe-baseline.txt`、`commit-msg-allow.txt`（提交信息豁免清单，非数值基线）、`windows-indep-exclude.txt`（Windows 独立工程覆盖账，行形 `<路径> | <理由>`） |
| `platform/` | 工作流直调的平台腿、esp 专用门与自检 | `cross-*.sh`、`sim-*.sh`、`*-check.sh`、`matrix.sh`、`docs_gate_selftest.sh` 等 |

搬动规则：脚本文件名是工作流审计的判据锚（`workflow_rules.py` 的 `JOB_STEPS` / `CHIP_MATRIX`
按名钉住），改名须同批评审；基线内容不按路径登记，搬动不改数值。

**引用面审计方法（2026-12-01 批488）**：按文件名 grep 判"零引用"会漏两类活件——
① Python 同目录 import（`from workflow_common import …` 不含 `.py`）；② 动态名拼接
（`platforms.yml` 用 `${{ matrix.chip }}-periph-base-check.sh` 调
`esp32s3-periph-base-check.sh`）。故审计死入口时必须同时搜**模块名**与
`*-periph-base-check` 这类**后缀模式**。实审覆盖 `rock3-tools/ci/**` 与 `rock3-tools/deploy/*`
的全部追踪入口（`git ls-files` 口径；件数以命令输出为准，不抄数字），结果为
**零死件**：5 个"代码面零命中"逐个裁定为
2 例 import 误报、1 例动态拼接、2 例 README 登记的真板手动工具
（`audio-rec.sh` 音频收流、`console-log.py` 串口采集）。

**步骤体拆分（2026-11-20）**：`check.sh` 保留 `step` 标题与调用序；各步实现按族放
`rock3-tools/ci/steps/<id>.sh`，由入口显式 source。`gate_steps_audit.py` 仍解析入口的
`step` 行，步骤清单与顺序不因搬文件而失锚。当前已拆：`4b`（独立工程 clippy）、
`5`（文档门）、`6`（测试接线）、`7`（§13 静态断言五门）、`8`（件级判据三门）、
`9d`/`9e`（生成物一致性 / 行程真值单点）、`9y`（跨平台可编面）、`9a`（角色覆盖）、
`9n`/`9c`/`9r`/`9z`（四个静态门）、`9w`（依赖面禁令）、`10`（门 d 面板覆盖率）、
`13`（仓面卫生门）、`14`（装载门体量基线）、`16`（源文件行数门）、`17`（发布/
部署面清单对拍）、`18`（两轨启动参数对表）——20 件与 `check.sh` 的 source 行一一
对应（批563 复核）。

| 步 | 命令 | 覆盖 |
|---|---|---|
| ① | `cargo check --all-targets --workspace`（在 `rock3-base/runtime`） | 编译，含 `#[cfg(test)]` 目标 |
| ①b | `cargo test --workspace` | 全量测试，兜住未被点名的守护用例 |
| ② | `cargo test -p rr-registry --test contract` | manifest schema 校验 + 注册表形状 pin |
| ②b | `cargo test --manifest-path rock3-tools/cli/rr3-mkmod/Cargo.toml` | mkmod 产物即契约（独立包，①b 覆盖不到） |
| ③ | `cargo test -p rr-registry topics_prefix` | 主题前缀归属（② 那个测试目标里的筛选子集） |
| ④ | 逐工程 `cargo check -q --all-targets --manifest-path <dir>/Cargo.toml`（`rock3-modules/` + `rock3-tools/` + `rock3-base/ota/`，显式排除 `rock3-base/runtime/*`） | 仓内**所有独立 Rust 工程**编译：它们各自成 workspace，①/①b 打不到 |
| ⑤ | 遍历 `git -c core.quotepath=false ls-files '*.md'`（全集进门，无排除），逐个判 `[ -s ]`，取 markdown 链接括号里的相对路径目标判其是否存在（剥码单点在 `audit/md_prose.py`：围栏代码块与等长反引号行内代码——可跨行——先剥，证据引用不是链接，批445/454）；再把 `rock3-docs/README.md` 的链接归一成仓根路径，对每个已跟踪 README 查它在导航里有没有一条链接；第四判据查 rock3-docs/ 之外的 md 是否全为 `README.md`（`rock3-base/os/` 与仓根 `README_zh.md` 豁免），第五判据查 rock3-docs/ 根是否只留 `README.md` / `status.md` / `status-history.md` | 已跟踪 md **不得为空**、相对链接**不得断**、README **不得漏进 `rock3-docs/README.md`**、rock3-docs/ 之外与 rock3-docs/ 根**不得散落**专题文档（2026-11-25 批46 / 2026-11-27 批59）：四类违规逐条打印（`空文档` / `断链` / `导航漏链` / `散落文档`）后整步 FAIL；md 列表与 `rock3-docs/README.md` 的链接列表**打空即判门禁失效、不放行**（与 ④ 同口径） |
| ⑥ | 遍历 `modules tools base` 下各独立 Rust 工程 `cargo test -q`（find 口径与 ④ 全同，含 esp 两工程排除；brain 是 Python 无 Cargo.toml 自然跳过，其 tests/ 由 CI brain-unittest job 覆盖） | architecture §13 **格格双达标·接线 CI**（0.0.5 批E 立步，收口批 E' 扩全量）：全部独立工程的 tests 必须真跑在门禁里——批E 深挖发现 rock3-tools/sim/rr3-sim 的 #[test] 处于"④ 只 check 不跑"的死角，扩口径封死；0 测试工程在此红，≥1 通过断言与 ①b 同口径 |
| ⑦ | 五件静态扫描（详见脚本 ⑦ 段注释）：⑦-a 机制核与件面目录（rr-mech 全部（0.0.5 批M 起，MC-10 L-4 补）+ rr-core 全部 + rr-hal-api + rr-ipc protocol/ + transport/mod.rs + **`rock3-modules/*/atoms/*/*.rs`**，批K H2 起）剥行注释后 grep 厂商/产品/芯片/器件禁词与 `if.*(vendor\|product)`；⑦-b 遍历 `rock3-modules/*/composite.toml` 的 `[assemble].atoms` 逐成员判 `atoms/<名>/atom.toml` 存在；⑦-c 逐原子件按 module.toml `lang` 数据位选件形（只认 rust 五件套；python 两件式随 ADR-0016 裁定 3 退役，0.0.8 批338）+ 逐组合件判入口/实现实体；⑦-d `wc -l` 断言全部装配入口 ≤80 行（入口路径亦按 `lang` 推导——零件名零硬编码，0.0.5 批M MC-10 L-2）；⑦-e 门禁清单自指判等（⑦-a 扫面名集 A 逐名须在 conventions §2 与本文 ⑦ 行齐 + `rr-core-xtensa-check.sh` 的 `-p` 目标集 ⊆ A——代码唯一真值、文档向代码看齐，批M MC-10 L-4） | architecture §13 **静态执法子集**（0.0.5 批E）：零策略载荷 / `F⊗F` 非法+禁薄胶水存在性 / 五件套齐全 / 入口体量 / 门禁清单自指判等，全 **fail-closed**、逐条点名后整步 FAIL。"每格一件·不留空格"反向断言在 ② 步 rr-registry 仓扫描测试（查册真值处执法，不抄第二份）；契约冻结在 ①b/②、层界单向属链接图断言随主承载层实施批接线 |
| ⑧ | 三门（详见脚本 ⑧ 段注释）：⑧-a 两腿对拍计数门（格两轴读 `rock3-contracts/capability/slots.toml`：`status` 判分母 + `tier_scope` 记档位适用并校验非空/档名在册 join atom.toml provides——normal 格须 `fn parity_leg1_*` + `fn parity_leg2_*` 各 ≥1，placeholder 记不适用、retired 退出分母；件形按 module.toml `lang` 判（只认 rust；python 两件式随 ADR-0016 退役），不再用 `[ ! -f mech.rs ]` 存在性启发式；C10 stub 反例自证内置且须由**对拍计数**拦下，批M MC-10 L-2）；⑧-b 依赖闭包 grep 门（`rock3-modules/*/atoms/*/*.rs` 非 test 面，行注释与 `#[cfg(test)]` 块先剥——L0 = `std::`（含 `use std::`/`extern crate std`/全限定内联），L1 = L0 + `serde_json`）；⑧-c 注入面校验门（rr-registry contract injection 用例**显式过滤器**，打空即红——形状级含 **L-5 空面规则**：`handles`/`ops` 两数组均空须明写 `no_injection = true`） | architecture §4.0.3 判据② + §13 表（0.0.5 批K H2）：件级对拍可机器计数（只有腿一记未达标）/ 件面依赖分级执法（L0/L1 两级）/ 注入面永远有真值单点在门里，全 **fail-closed**、逐条点名后整步 FAIL |
| ⑨-d | `steps/9d.sh`（`cd rock3-tools/cli/rr3-codegen && cargo run --locked -q -- --check`） | 生成物一致性门（批N1 n1-8 建成，全案 §8 门 f；第十三批扩探针布局）：三份生成物同一判据——真值点 `rock3-contracts/{topics,face-expressions}.toml` → `rock3-tools/firmware/esp32-periph-base/src/topics_gen.rs`、`rock3-hardware/esp32-mini/axis/*.toml` → `axis_gen.rs`、`rock3-contracts/wire/envelope.schema.json` → `rock3-tools/probes/pi-periph-probe/envelope_gen.py`；重跑生成器 diff 为空，漂移即 FAIL 并点名重生成命令 |
| ⑨-w | 静态扫描（详见脚本 ⑨-w 段注释） | 依赖面禁令（基-35，0.0.5 增补轮六第 0.5 步建门，全 **fail-closed**、枚举打空即门禁失效）：① 逐单元 `rock3-modules/*/Cargo.toml` 必须直依 `rr-hal-api`——契约符号的依赖面在 Cargo 清单可证，不经 rr-hal re-export 隐性传递；② `rock3-modules/**` 全部 `.rs` 的 use 面（行注释先剥）`rr_hal::` 引用仅许**冻结白名单四类**（`backend::*` 装配选择函数／`sim` 承载／`provision_store` 第 8 能力面 trait 住实现 crate／`Rr3PcmStream` std 侧承载类型），白名单外（含 crate 根花括号多导 `rr_hal::{`——多导可把契约符号与白名单混进一行，扫描面不可分词）逐行点名即 FAIL；③ 板侧 `rock3-tools/firmware/esp32-periph-base/Cargo.toml` 禁实现 crate `rr-hal`/`rr-bus`/`rrd`（architecture §14 全量口径；`rock3-tools/sim/rr3-sim` 是 CI/无头开发承载工具，豁免）；④ 单元须直依 `rr-bus-api` 且不得列 `rr-bus`，use 面零 `rr_bus::`（白名单条目数对基线只降不升）；⑤ **依赖键 TOML 形态核**（批435）：`audit/cargo_deps.py` 按 TOML 语义收全 `dependencies/dev/build` 与 `target.*` 专属表的键名——`[dependencies.rr-hal]` 段形式、`dependencies.rr-hal = …` 点键不再旁路行匹配（负例实测曾判 PASS）。窄化两敞口（装配上移／`rr-bus` 契约面化）随收口行入 [status.md](../../rock3-docs/docs-rock/status.md) 敞口表 |
| ⑨-n | 判据静态扫描（详见脚本 ⑨-n 段注释） | 注入路径唯一门 n 静态面执法位（n1-11，全案 §8 门 n / 施工图 Task 8 Step 2）：键名单自代码常量 `RR3_PIN_DERIVED_KEYS`（`rrd/src/profile.rs`）awk 导出——单真值点不抄第二份，键集扩缩自动跟随；扫面前件 fail-closed 四查（声明数非空 / 实解析数非零 / 两数判等 / profiles 份数非零，任一不成立即"门禁失效，不放行"）；逐 `rock3-profiles/*.toml` 扫 `[hardware]` 段（行注释先剥）出现物理键任一即逐行点名（file:line）后 FAIL——稳态＝物理键一律 `[pins]` 派生，`[hardware]` 只留非引脚键 `alsa_device`/`link_ifname`（批N3 件六 SPI 词形收口：`spi_device` 已进派生键集、扫面 8 键，敞口 18 行已结）；装载期判据实体与反例用例在 `rrd/src/profile.rs` 门 n 段（经步 ①b 进 CI） |

| ⑩ | `steps/10.sh`（读 contracts 快照与分母基线） | 面板覆盖率对账（门 d）：分子 = covers 申报 + applies 生效路径，分母 = 字段级五路并集；红账 0、分母下限 83，缩分母即红 |
| ⑪ | `python3 rock3-tools/ci/audit/allow_ledger.py`（真值 `baseline/allow-ledger.txt`） | 豁免账（批699 立、批700 扩）：无条件 `#[allow(dead_code)]` 与 `#[allow(unused_imports)]` 逐项必须有理由与解除条件，判据是**逐文件逐 kind 条数相等**（只看总数会掩盖搬家）；账缺项 / 源码多出 / 条数不符任一即红，账打空即门禁失效。`cfg_attr(not(...), allow(...))` 是平台条件编译，不进账；内层 `#![allow(...)]` 计入 |
| ⑫ | `python3 rock3-tools/ci/audit/metrics.py`（真值 `metrics-baseline.json`） | 质量度量门：重复率 ≤3%（**扫面含 `.rs`/`.py`/`.sh`**，批695：脚本面走同一张 W=10 窗口表、注释与引号内容折占位；实测 0.94%＝Rust 0.45% ＋ 脚本面约 2.4%）、CC 均值 ≤2.47（2026-12-02 批558 跟到实测水位）/ 最大 ≤8、生产函数 >80/>60/>50 行均 =0、生产 panic 落点 0（回涨时点名 file:line，批453）、>20B 生产函数名 0、≥1000ms 长睡 0；后四项与 CC 是 Rust 口径；**Python 单列一档（批698）**：`.py` 全量按 `audit/metrics_py.py` 的同族判定点测 CC，基线 `py_cc_mean_max` / `py_cc_max_fn`（4.74 / 33）只降不升、不与 Rust 的 2.5/8 合并；基线只降不升 |
| ⑬ | `steps/13.sh`（git grep + git status + 三条 audit） | 仓面卫生门：追踪文件无本机绝对路径（规则正文/回执存档仅行内代码里的反例豁免，判据单点 `audit/path_scan.py` 剥围栏代码块与等长反引号配对，代码外出现即红，批447）、无构建目录、源码类新件必须入册、shell `$name` 后接非 ASCII 即红、提交信息与身份无本机标识、`.rs` 的 `include_str!/include_bytes!` 相对路径必须可解析（批430：搬层后路径落空是编译期才炸的错） |
| ⑭ | `steps/14.sh` | 装载门体量基线门（裁-13/基-38）：装配单锚函数的块行数、`read_to_string` 样板数、rr-registry 同形函数数按 `gate-size-baseline.txt` 只降不升；锚函数缺失、基线形状坏、同形函数扫面打空或计数为 0 即红（fail-closed） |
| ⑮ | `python3 rock3-tools/ci/audit/lockio_audit.py`（先 `--self-test`） | 锁内 I/O 门：`lock·log` 同行 / 条件位临时 guard 延寿到块体 / 直调会写待落盘日志的 registry 方法（单行与跨行方法链同禁）；扫面打空即门禁失效；gate `scripts` 同源执法 |
| ⑯ | `steps/16.sh` | 源文件行数门：每个 `.rs/.py/.sh` <500 行（铁律，2026-11-22 收紧）；按 `gate-lines-baseline.txt` 只降不升 |
| ⑰ | `steps/17.sh`（`python3 rock3-tools/ci/audit/release_sets.py`，自检在 gate `scripts`） | 发布/部署面清单对拍：仓内真值（`rock3-modules/rr3-*/module.toml`）/ 发布策略（`PUBLISH_MODULES` + publish.yml 构建循环）/ 镜像（stage-image 两处装机 + image-smoke 起齐与阈值）/ 板侧派生（pack-bundle、pack-arm64 走 `runtime-members` 且留 brain 例外）必须同一集合；缺/多逐项点名 |
| ⑱ | `python3 rock3-tools/ci/audit/two_track.py --self-test` ＋ `--root .`（`steps/18.sh`） | 两轨启动参数对表（批498）：出厂轨 S99rrd（`post-build.sh` heredoc）与发行版轨 `rrd.service` 的 `--socket/--contracts/--profile` 三参数、`RR3_REBOOT_OK=1`、`amixer -c Device sset PCM 100%` 必须同源——批469–476 的对表是一次性人工动作，只改一边此前不会红（buildroot 断言只核 S99rrd 自身接线串）；自检两例随步执行 |
| ⑲ | `python3 rock3-tools/ci/audit/workflows_audit.py --self-test` ＋ 结构审计（批646） | 流水线结构审计本地入口：与 gate `scripts` 两步逐字同源（同一脚本，不抄规则）——并发组 / job 超时 / action 版本矩阵 / 权限与失败显形 / 五芯片矩阵腿 / 发布面完整性 / 制品托管 / 入口与命令钉住；此前只在 CI 跑，本地改 workflow 会"本地绿、推送后红"；python3 缺位按 SKIP 明说（同 ⑮） |
| ⑳ | `bash rock3-tools/ci/platform/supply-audit.sh`（非 strict；无 cargo-deny 时脚本自带 SKIP 明说） | 供应链审计本地入口（批780）：许可证 / RustSec 公告 / 来源白名单 / 通配依赖，策略真值 `.cargo/deny.toml`，全部工程根逐项审计；CI `supply` 作业仍 `--strict` 执法（工具缺位判红，禁止 SKIP 冒充通过）。动机实证：2026-12-07 RUSTSEC-2026-0649 首拍红而本地门全绿（批778 修） |

## 机制取证台账（2026-11-30 批441）

自检夹具绿与"真实执法入口会红"是两件事：本表只登记**在真实路径上做过负例或
自检且当场红**的机制（逐条细节与还原方式见
[conventions-receipts](../../rock3-docs/docs-rock/process/conventions-receipts.md)）。新增机制或
改判据须同批补一行，否则"门在跑"与"门会红"之间的账又会分开。

| 机制 | 判据位置 | 负例证据 |
|---|---|---|
| ⑨-w 依赖面 | `steps/9w.sh` ＋ `audit/cargo_deps.py` | 批435：板侧 `[dependencies.rr-hal]` 段、单元 `[dependencies.rr-bus]` 段均 exit 1；批464：解析自检四例接入 gate `scripts` |
| ⑩ 门 d 面板覆盖 | `steps/10.sh` | 批436：covers 注入 `ops/not_a_field` → 越界 1 笔、fail=1 |
| ⑪ 死码豁免账 | `audit/allow_ledger.py` | 批699 立门：账实 12 处/5 文件一致即 PASS；自检五例（账实一致 / 源码多出 / 账本多余 / 行形坏 / `cfg_attr` 不进账），实跑曾抓出内层 `#![allow(dead_code)]` 漏计一例 |
| ⑭ 装载门体量 | `steps/14.sh` | 批436：锚函数注入读表行 20>19、失锚、扫面打空/计数为 0 均红（后两例同批修） |
| ⑮ 锁内 I/O | `audit/lockio_audit.py` | 批436：R1 临时件与 R3 跨行链（修前曾 PASS）均红；自检四负例 |
| ⑯ 源文件行数 | `steps/16.sh` | 批439：`git add -N` 造 500 行件 → 硬线 1>0 并点名文件 |
| ⑬ 仓面卫生 | `steps/13.sh` ＋ `audit/path_scan.py` | 批439：`rock3-docs/status.md` 写入本机路径 → `rock3-docs/status.md:264` 点名；批447：回执里裸路径行号点名、跨行行内代码反例放行、剥除语义自检五例；批430 include 路径负例 |
| ⑰ 发布/部署面 | `audit/release_sets.py` | 批437：临时根删装机循环 `power` → 行 50 点名；自检 13 负例 |
| 三远端一致性 | `ci-status.sh` 的 `rr3_remote_sync` | 自检两例（本地 bare 仓同哈希放行 / 一远落后点名）；真跑 `REMOTE 三远端同哈希：origin=… github=… gitcode=…`（批568） |
| 流水线结构 | `audit/workflows_audit.py` | 批437：临时根削 `scripts` 超时 → job 级点名；批490：真仓删 buildroot 的 `scope` job 并把 `image` 的 `needs` 摘掉 → `缺 job scope（覆盖契约被削，改表须同批评审）` 独立命中（needs 悬空检查在摘 needs 后失效，这正是补钉的理由）；批491：scripts job 的 19 条逐件自检全部入册，真仓删 `ci-status.sh --self-test` 一行 → `job scripts 缺判据入口 rock3-tools/ci/ci-status.sh（门禁空转）`；批492：buildroot 三条 job 的判据入口入册（scope 双命令 / image 的 `buildroot-image-check.sh` / release 的 `release-tag.sh`＋`oras push`＋`release-verify.sh`），真仓把 image 的判据命令换成 `echo` → `job image 缺判据入口 bash rock3-tools/ci/platform/buildroot-image-check.sh（镜像面覆盖静默消失）`；批493：宿主/自治/对拍四腿（host-macos / host-windows / autonomy-face / ipct003）判据入口入册，**并修遍历面根因**（`JOB_STEPS` 原只随 `CHIP_MATRIX` 遍历，新表项永不被检查），真仓把 `autonomy-face` 换 `echo` → 点名一条，其余三腿不误报；恢复后 rc=0；条数以 `--self-test` 输出为准；批538：矩阵腿补钉目标 ISA 单测步骤（`cross-tests.sh` 与 `matrix.mode != 'native'`），自检正反两例（删步骤被抓 / 在场不误报）；批539：矩阵腿其余五条判据步骤（golden 对拍 / 包契约 / 装机负例 / 执行冒烟 / 产物上传）逐条入锚，自检改为"完整腿零误报 + 逐针移除必点名"（针表 import 自规则核，扩表自动纳入）；批540：锚只认活行——被 `#` 注释掉的步骤不算在场（自检两例：注释 step 仍点名、注释 paths-ignore 仍点名）；批541：活行口径下沉 `workflow_common.live_needle` 并覆盖发布面（build / riscv / merge / firmware / release-verify / distro / buildroot 入口 / 匿名回读），自检一例（注释出包步骤仍点名）；批574：**ESP 工具链消费者镜像钉版**入锚（引用 `./.github/actions/esp-toolchain` 的 job 必须 `runs-on: ubuntu-24.04`），真仓把 integration `matrix` 改回 `ubuntu-latest` → `job matrix 用 esp-toolchain 但 runs-on: ubuntu-latest（须钉 ubuntu-24.04…）`、rc=1，恢复后 rc=0；自检四例（钉版零误报 / 漂移 / 缺 runs-on / 注释掉的消费不算） |
| 镜像面清单同源 | `audit/image_scope.py`（经 workflows_audit 调用） | 批480：临时删 `buildroot.yml` 的 `rock3-tools/deploy/ota-bundle.sh` paths 项 → `镜像面清单失配：…paths 有 …scope 未覆盖`；反向删 scope 分支 → `…的镜像面有 …paths 未列`；批481：paths 与 scope 同时删该项、只留 job 引用 → `…job 引用 rock3-tools/deploy/ota-bundle.sh，paths 未列`；三向注入均精确点名，恢复后 rc=0；批557：`buildroot-scope.sh` 移出触发面后经 `REF_EXEMPT`（带理由）放行、真仓审计 PASS，批555 漏 marker 的 scope 真红（gate 点名）为负例实证 |
| 两轨启动参数 | `audit/two_track.py`（check.sh ⑱） | 批498：真仓把 `rrd.service` 的 profile 改 `default.toml` → `--profile unit=…default.toml 出厂=…distro.toml`；出厂侧 amixer 电平改 90% → `缺 amixer 预置（amixer -c Device sset PCM 100%）`；两向注入精确点名，恢复后 rc=0。批506 补盲区：板级 drop-in（`boards/*/etc/systemd/system/rrd.service.d/*.conf`）重定义 `ExecStart`/`ExecStartPre`/`ExecStartPost` 时 unit 文本不变、对表会照旧判绿——现逐条点名 `文件:行`；真仓注入 `ExecStart=` 到 `pi4b-solo.conf` → rc=1 并精确点名，恢复后 rc=0。批507 再补"同源但都错"：`--profile` 的装机名必须在仓内有 `rock3-profiles/<名>`——两侧同时改成 `distro-bogus.toml` 时旧判据会绿，现在 rc=1 点名"仓内不存在"；自检共四例 |
| 生产面整读点（⑨-aa，批823/824/827/828/829/831） | `audit/read_face.py`（`check.sh` ⑨-aa） | 自检四例（`read_to_string` 命中 / 整文件 `read` 命中 / `cfg(test)` 块放行 / 注释放行）；真仓往 `rrd/src/axis.rs` 生产段注入 `std::fs::read_to_string` → `rock3-base/runtime/services/rrd/src/axis.rs:41` 点名、rc=1；批827 扩 `rock3-base/ota`、批828 扩 `rock3-tools/cli/rr3-ctl`、批829 扩板侧 `rock3-tools/firmware/pi-periph-base`、批831 扩 `rock3-tools/cli/rr3-pack`，生产源零命中 rc=0（份数以实跑为准） |
| 门禁步骤清单 | `audit/gate_steps_audit.py` | 批437：清单追加 `⑳ zz` → 第 32 步缺失 |
| 漂红巡检 | `ci-status.sh` ＋ `lib/ci_verdict.py` | 批440：真红 run `46409385131` 点名 2 个 job 与失败步骤；批466：真取消作业（run `46479246006` 的 `host-macos`，runner 未获取）点名并标因；批471：真取消 run `46507810837` 分类 rc=2（仅取消作业计未定、打印"覆盖未发生"）；批479：真实 platforms run 逐腿配名打印 `CHIPS  五芯片具名腿 5/5`（缺腿夹具自检 rc=2）；批484：真实巡检打印 `RATE  剩余 12/60（匿名）`，自检两例（头缺失明说未知）；批486：真实巡检打印 `SLOW  最慢腿 esp32-gates / ESP32（classic）  19.1 min`（取数同 jobs 响应），自检两例（取最长/在跑不参与）；批694：真实巡检打印 `CACHE  9.76/10 GB（esp 8.64 / rust 0.79 / apt 0.31 / docker 0.03）最旧未访问 3 天：…`，越 90% 追加一行告警，判据住 `lib/ci_cache.py`（自检四例：分族/告警线/坏时间戳/空表），条数以输出为准；批805：真实 outage 期间打印 `OUTAGE  GitHub Actions: major_outage（外部故障；缺 run 按未定计，不是覆盖缺口）`，自检三例（operational/outage/坏档） |
| 红拍取证（批661） | `ci-status.sh --head <sha>` | 按 `head_sha` 直查历史头 runs（滑出分支 20 条窗口后仍可审计；跳过周程/远端面，只回答该头结论 + 红作业 + 注解原文）。实证 `bc5df39` 的 gate release 红：`RED-HINT` 逐字复现手工四步（失败用例 + `conn.rs:214:10`），rc=1；绿头 `b552941` rc=0、默认模式不变。同批根因修复：`fetch_json_soft` 旧实现只认含 `jobs` 数组的对象，annotations 端点裸数组被误报 `json`——`RED-HINT` 对真实 API 从未成功（自检把取数层 mock 掉）；现按端点声明形状（`jobs`/`array`）走 `rr3_json_shape` 单点，自检补四断言。批664 结构收口：取证面收成 `rr3_audit_exit` 入口早退（正常流程零门，新增补取块结构上进不了取证面），判决/渲染共用 `rr3_verdict_report`；窗口验形抽 `rr3_window_ok` 并补两例自检（条数以 `--self-test` 输出为准） |
| 周程结论 | `lib/ci_sched.py` ＋ `ci-status.sh` 的 `rr3_aux_merge`（批571 起与发布面共用） | 批570：自检十例（真红/未收口/取消/失活且红时红优先）＋合流六例；真跑五条周程打印 `结论 success` 且 rc 不变——此前同一份响应只读 `created_at`，红 run 出窗口后无人判 |
| 发布面结论 | `lib/ci_release.py` ＋ `rr3_aux_merge` | 批571：自检六例（绿/真红/取消/未收口/无 run/形状坏）＋CLI 两例；真跑打印 `REL  发布面 publish 最近 run（workflow_dispatch @ dev/hubs-01）：结论 success`——此前标签构建红无判据消费 |
| 卡点 | `lib/ci_busy.py` ＋ `ci_status_notes.sh` 的 `stuck_note` | 批572：自检六例（阈值/排序/在跑步骤/全排队/已收口/错误体）＋壳面四例（时长/跳过 platforms/渲染两态）；真跑 `RUNNING` 行带 `已运行 Nm`，超过 20 分钟的非 platforms 腿打印 `STUCK … job … 步骤 …`——此前只有 platforms 有 `SLOW` |
| 质量度量 | `audit/metrics.py` | 批426：60 行长函数与新增 unwrap 当场红 |
| 稳态实时性门 | `audit/ci_steady.py`（`--summary` 由 `sim-chain.sh` 在 job 内调用） | 批487：稳态段开启而日志无「稳态摘要：」行 → `::error title=sim-chain 实时性::…判据前件缺失（fail-closed）`；`RR3_SIM_HOLD_MS=0` 只打印 `SKIP` 不判（显式关闭 ≠ 静默失效） |
| ⑤ 文档门 | `steps/5.sh` | 批442：`rock3-docs/status.md` 写断链 → `断链 rock3-docs/status.md -> nope-442.md`、fail=1；批445：代码块/行内代码里的字面链接不误报（自检十例）；批697：新增 `⑤-s 敞口表 ↔ 分类视图对表`（`audit/status_view.py`，自检七例）——敞口表"状态"列（`结项`/`敞开`）的编号集合必须与表尾视图名单相等，实测把 `#1` 从 `结项` 改成 `敞开` 即点名"视图列了但表里不是结项：[1]" |
| unsafe 注释审计 | `audit/unsafe_audit.py` | 批442：临时未注释 `unsafe` → `1 > 基线 0` 并点名 file:line |
| 基线只降不升 | `audit/baselines_audit.py` | 批442：`hard_500 0 → 5` → `FAIL …（只降不升）`、rc=1 |
| 提交面审计 | `audit/commit_msg_audit.py` ＋ `steps/13.sh` | 批463：临时工作树造"提交信息含本机用户目录绝对路径"的提交 → `NEW 47779aa9`、rc=1；主仓同判据 rc=0 |
| 部署包契约 | `platform/bundle-contract.sh` | 批464：自检五例接入 gate `scripts`；缺 `config.toml`、非 ELF、commit 不符均退 1 |
| 多架构清单 | `platform/manifest-platforms.py` | 批464：自检三例接入 gate `scripts`；缺架构与非 index 均按预期拒绝（退 1） |

**尚未负例取证（排期）**：⑥ 测试接线与 ①b/④ 编译面（由真实红暴露，无独立
负例，本地不许构建）、release-verify 实跑（需 tag 与凭据窗口，归批345 发布窗）。

**基线只降不升审计（`baselines_audit.py`，gate `scripts` job）**：把 `rock3-tools/ci/baseline/*-baseline.*`
与 base ref 的同名文件逐键比对——已存在的键上调即红；新键/缺键告警；未登记基线文件即红。
比对点取 `merge-base(HEAD, base)`，避免把 base 分支自身的前进误判成回涨。

**SKIP 纪律（`skip.sh`，gate `scripts` job）**：esp 专用门的工具链缺位判据统一走
`rr3_skip`——本地开发机缺工具链 = SKIP（exit 0），CI 内缺工具链 = FAIL（exit 1）。
理由：这些工程被 `check.sh` ④/⑥ 显式排除，专用门是唯一编译执法位；门一 SKIP，
它们就变成"零覆盖但流水线绿"。

**发布点执法（`release-tag.sh`，gate `scripts` job 自检）**：publish / buildroot 的发布腿
经它取 `tag=` / `version=`——tag 必须与仓根 `VERSION` 同源且指向 `release(vX.Y.Z)` 提交，
否则非 0 退出。版本纪律全文见 [conventions §7](../../rock3-docs/docs-rock/process/conventions.md)。

**门禁步骤清单（`gate_steps_audit.py`，gate `scripts` job）**：把 `check.sh` 的
`step`/`printf` 出口解析成有序清单，与 `gate_steps.txt` 逐字比对——删除、新增、
改名、换序任一发生即红；并断言门号唯一（同一 token 两次即双义红，子号 `①b`/`⑨-a`
各有独立身份）。它是"删掉一个 step 不会红"与"一号两门"两个盲区的机器判据。

**⑨-a…⑨-z 各门**（门 a/c/r/y/z 等，后续批次续增）：判据以 `check.sh` 各 `step`
段注释为唯一真值，本表不逐行抄录——抄一份就多一处漂移面。

**CI 稳态取数（`ci_steady.py`，只读，无需 token）**：`python3 rock3-tools/ci/audit/ci_steady.py
[--head <sha>] [--repo owner/name] [--assert] [--summary <file|->]` 按 head 找 `sim-chain`
check-run、读 annotations 打出一行稳态摘要（since / 续命峰值 / 看门狗下限 / 写超时 /
慢写 / 落盘峰值 / `boot_max`）；`--assert` 按定稿阈值判该摘要（缺键/越界退 3），
`--summary` 判本地摘要文件（`sim-chain.sh` 在 job 内用它做硬门，不依赖注解上传时序）。
job 日志匿名 403，注解是唯一无需凭据的取数通道；**取不到数值即非 0 退出**——不拿
"没查到"当"健康"。同一纪律在 job 内（批487）：`sim-chain.sh` 的实时性硬门只在
`RR3_SIM_HOLD_MS=0`（显式关闭稳态段）时打印 `SKIP` 并跳过；**稳态段开启而日志无
「稳态摘要：」行即红**（fail-closed）——旧实现按"摘要为空就跳过"，摘要一旦因 sim
改动或输出截断消失，整道实时性门静默变绿。

**每步跑多少条测试不在本文件登记**：唯一落点是
[`rock3-docs/process/conventions.md`](../../rock3-docs/docs-rock/process/conventions.md) §2（含两平台条数为何不等的
逐条解释）。本文件只写"跑什么命令、为什么这么跑"。

两处设计约束（改动前请读脚本头部注释）：

1. **① 必须带 `--all-targets`**：普通 `cargo check` 不编译测试目标，测试代码里的类型错误
   会一路绿灯（实测注入 E0308 后裸 check 退 0）。
2. **测试步不止看退出码**：`cargo` 对打空的过滤器仍以 0 退出（fail-open）。所以每步还须
   在输出里同时出现行首的 `running N tests`（N≥1）与 `test result: ok. N passed`（N≥1）
   才判 PASS，封死"过滤器笔误/测试集改名"造成的静默放行。

CI 单一事实源在 [`.github/workflows/`](../../.github/workflows)（目录本身即清单——
workflow 增删改名单，本文件不抄）
（R30 裁定，2026-10-11：atomgit 无流水线功能，CI 改走 GitHub Actions；R27 时代
`.gitcode/workflows/` 路径作废，`.gitcode/` 已删除），本脚本才是实际门禁。
**合入前必须本地跑绿**，退出码非 0 即不合入。

## 供应链审计入口：`supply-audit.sh`

[supply-audit.sh](platform/supply-audit.sh) 不发散策略，只枚举工程根并逐项调用
`cargo deny check --locked`：工程根 = `rock3-base/runtime` 工作区 + `rock3-modules/`、`rock3-tools/`、
`rock3-base/ota/` 下各自带锁文件的独立工程（工作区成员不重复执法）。判据唯一真源是
[`.cargo/deny.toml`](../../.cargo/deny.toml)——许可证显式白名单、RustSec 公告、来源白名单、通配依赖。
本机未装 cargo-deny 时 SKIP 并明说；CI 以 `--strict` 执法，工具缺位即红（不由 SKIP
冒充通过）。

## CI 漂红巡检入口：`ci-status.sh`

[ci-status.sh](ci-status.sh) 把"每拍核对漂红"固化成一条只读命令（批482 按职责下沉：
主脚本只留编排，取数住 [lib/ci_fetch.sh](lib/ci_fetch.sh)、渲染住
[lib/ci_status_notes.sh](lib/ci_status_notes.sh)（红 run 作业级点名、五芯片覆盖与
卡点，批547/572 按职责拆分）、后置辅助面编排住
[lib/ci_status_aux.sh](lib/ci_status_aux.sh)（卡点/周程/发布面的调用与合流，
批575）、取数/收口助手住 [lib/ci_status_flow.sh](lib/ci_status_flow.sh)（补取记忆、
文档面与 workflow 触发面、逐 workflow 覆盖缺口、异常退出映射，批603）、自检夹具住
[lib/ci_selftest.sh](lib/ci_selftest.sh)（自检入口与域用例编排）、
[lib/ci_selftest_assert.sh](lib/ci_selftest_assert.sh)（通用断言助手，批604）与 [lib/ci_selftest_cover.sh](lib/ci_selftest_cover.sh)（按判据域拆分）、判据住 `lib/ci_verdict.py`（runs 面）／
`lib/ci_jobs.py`（作业面，批575）／`lib/ci_sched.py`，
主文件只留扩展余量）：**两级取数**——先取目标分支最近 20 条 run（1 次请求），每拍必跑的五条门禁流水线
（gate/integration/platforms/buildroot/hosts）若不在窗口里，再按 workflow 各补一条
`per_page=1`。HTTP 403/429 在取数层直接点名"限流"并退 2（不落到"响应不可解析/
合并失败"，批551）。**逐 workflow 覆盖缺口**（批536，取代批525 的"本地头共有几条 run"）：
每拍腿的最新 run 不在本地头时，按 `git diff <该头> <本地头>` 判改动面——全为
`rock3-docs/**` 或 `*.md` 则缺席合法（paths-ignore 会跳过它），否则记缺口并打印
`COVER  本地头 … 缺 … 的 run`（rc 由 0 提为 2）；gate 无 paths-ignore，停在旧头
永远算缺口。buildroot 是 paths 白名单（批548）：缺席是否合法按改动是否触达其
`on.push.paths` 判（模式真值读 `.github/workflows/buildroot.yml`，不维护第二份
名单）——触达且停在旧头才记缺口，纯文档或不相关改动跨过旧头不算；`COVER` 文案
按族分述（buildroot 说触发面，每拍腿说文档过滤，批549）。提交 30 分钟内
且有缺口时先按 workflow 各补一条并重新合并（打印
`RETRY  本地头 … 覆盖不全（缺 …）`）——索引按 workflow 分别滞后，只数总数会把半覆盖
读成覆盖；缺口含 buildroot 时复核循环按需补取它一条（批549）。复核第一步取
**无 branch 的全局 runs**（`per_page=100`，客户端按 `head_branch` 过滤，批608）——
`?branch=` 与 workflow+branch 端点实测滞后 30min+，全局列表一次请求即可见本地头；
逐 workflow 补取保留为兜底。复核仍有缺口则记
一笔 300s 记忆（批529），期内再问直接打印"本轮跳过（省匿名限额）"，新 run 最多晚
一个 TTL 被看见（窗口仍是主取数面）。**未推送本地头**（批545）：
`HEAD` 领先全部 `refs/remotes/*/<branch>` 时打印
`UNPUSHED  本地头 … 尚未推送到任何远端（跟踪引用在 …）`，跳过本轮补取与 `COVER`
（没推就没有 run，不是覆盖缺口）；无远端跟踪引用按 unknown 走原逻辑。**三远端
一致性**（批568）：对已配置的 origin/github/gitcode 各 `ls-remote` 同分支，
同哈希打印 `REMOTE  三远端同哈希：origin=… github=… gitcode=…`；不一致/缺分支/
不可达点名并把 rc=0 提为 2（未定）；未配置的远端跳过。git 协议不占 REST 限额——
这条把"每批手工核三指针"的铁律并进巡检。合并后交给判据（[lib/ci_verdict.py](lib/ci_verdict.py) 的 `--merge`，
`--self-test` 不触网：覆盖判据、合并、清单自守、作业点名、红 run 分类、五芯片覆盖
与周程活性/结论、发布面结论各面——条数以 `--self-test` 输出为准，本文件不抄；含
"两文件
合并后仍判红"的跨 workflow 回归钉与"清单与仓内 workflow 集合相等"自守）：任一最新一条
`failure` / `timed_out` /
`action_required` / `stale` 退出 1（作业级取数证实其中有真失败作业）；**周程最新
run 真红也退 1**（批570：周程判据此前只看活性，coverage 与 release-anon 的结论
没有任何判据消费）；**发布面 publish 最近一条真红也退 1**（批571：标签 run 不在
分支窗口，标签构建红会静默留在 ghcr 之外）；任一最新一条
仍在跑、本地头没有任何 run、某条每拍腿缺本地头的 run（COVER，批536）、本地头最新
一条被取消、红 run 的作业**全是 cancelled**
（runner 未获取/上游连带，覆盖未发生，批471）、或周程失活/最新 run 未收口/取数失败、
发布面未收口/取消/无 run/取数失败（批571）
退出 2
（未定不冒充绿——纯文档提交被 paths-ignore 跳过时，上一头的平台腿可能还在跑；取消只
允许由更新的本地头 run 覆盖，不能直接充当结论，批424 根因）；
全 success 退出 0。`cancelled` 不算红（同 ref 新推送由并发组取消，由下一拍补覆盖）。
**异常退出不冒领红**（批542）：脚本自身崩掉（`set -u` 未绑定变量、子命令异常等）也
会以 1 退出，那会被读成漂红；统一收尾把"收口标志未置位且原码 1"映射为 2（未定）并
打印"巡检脚本异常退出"，只有走完判据的 1 才是确证红。
**未收口状态**（批534）：`RUNNING` 行在头部注记状态——`queued` 打印
`（queued：尚未分配 runner）`，与 `in_progress` 分开：前者等 runner 容量，后者在跑
（耗时看 `SLOW`），其余非 `in_progress` 状态回显原词；两种卡法处置入口不同，不能
同形显示。**已运行时长**（批572）：未收口行尾注 `，已运行 Nm`（`created_at` 零额外
请求）——"没结论"与"等了半小时"必须一眼可分。**卡点**（批572）：非 platforms 的腿
超过 `STUCK_MIN=20` 分钟时，单取一次作业列表打印
`STUCK  gate（head …，已运行 32m）：job host-macos 步骤 "Run cargo test" 已运行 12m；
未完成作业 3 个（1 个排队）`；全部在排队则明说 runner 容量；platforms 的卡点由
`SLOW` 行用同一份 jobs 响应覆盖，不重复取数。该行只诊断、不改退出码（未收口已由
判据计未定）；取数失败按 `HTTP 403/429（限流）`、`curl rc=N`、`json` 归因。
常见巡检只花 1–2 次匿名请求（限额 60 次/小时）；逐 workflow 全取（7 次）会在频繁
巡检下打满限额，故只在门禁流水线缺席窗口时补取。**限额余量**（批484）：每次巡检
打印 `RATE  剩余 N/60（匿名）`，取自窗口响应的 `x-ratelimit-remaining` 头（零额外
请求）；低于 10 追加一行"接近限额"提示——取数失败时先分清是限流还是网络，这是
60 次/小时被打满过的教训（批423），余量未知时明说未知而不当满额；重置时刻取
`x-ratelimit-reset` 头（批560，零额外请求），打印准确的本机时刻而不是"下个整点"
（GitHub 按滚动窗口算，不保证整点）。**缓存预算**（批694）：每拍打印
`CACHE  <已用>/10 GB（分族）最旧未访问 N 天：<键>`，越 90% 追加一行"新缓存会被
静默驱逐"——预算打满后 `actions/cache` 写入失败不报错，构建退化为冷编而 run 仍是
绿的，唯一症状是"这拍突然慢了"。分族按键前缀（esp 工具链 / cargo 注册表 / rust /
apt / kernel / docker / 其他，批707 改为前缀表：`cargo-esp-…` 不再混进 esp 族），
越线那行还带驱逐预计（`最旧键 N 天未访问，预计 M 天后释放 X GB`，7 天驱逐线）。
**换代写窗口**（批783）：未越 90% 但余量小于现存最大单键时，另起一行点名
`余量 X GB < 最大单键 Y GB（族：键）`——换代新键写入会瞬时越预算，GitHub 按最近
访问 LRU 驱逐，可能把仍在用的族挤掉而这一拍 run 照样是绿的；该行提示换代选低频
窗口并在下一拍核对 CACHE 行。两种风险同源、触发条件不同，同拍只渲染更靠前的一条
（越 90% 时余量行不再叠加）。**分页下界**（批792）：`/actions/caches` 单页上限
100 条，响应被截断时另起一行明说"仅统计前 N 条（共 M 条），总量/余量为下界"——
不能让"看着没越线"掩盖被截掉的那部分（越线判据可能恰好被它打穿）。判据与渲染
单点在 `lib/ci_cache.py`；该行**只诊断、不改退出码**（容量事实不是代码结论），
取数失败明说未知。取数 1 次/拍。**清陈旧大键的机制面（批727）**：
`rock3-tools/ci/audit/cache_prune.py` 按 `rock3-tools/ci/baseline/cache-prune.txt`
（`<键前缀> | <理由>`，只收无生产者键）删除缓存，`cache-prune.yml` 在清单/机制/
自身变更时跑（也可手动 dispatch，`dry_run` 可只列不删）；凭据是仓库自带
`github.token`（job 级 `actions: write`），本地不需要也不应持有长期 PAT。**取数失败可归因**
（批543）：请求失败行回显 `curl rc=`（23 写盘 / 28 超时 / 6 DNS / 7 连接）；临时
目录建不起来先点名 TMPDIR 并按未定计——不把落盘问题报成网络/限流。403/429 的
限流行直接带响应头里的重置时刻（批561：最需要它的时候恰恰是已打满，走不到正常
收口的 `rate_note`）。**最慢腿耗时**
（批486）：`SLOW  最慢腿 <作业名> N.N min`，取自同一份 platforms jobs 响应（零额外
请求）——platforms 的墙钟由最慢腿决定；run 未收口时同一行带
`（run 未收口：另有 N 个作业未完成：<腿名…>；此值为已完成作业的最大值）`
（批526 加标记，批531 点名到腿——卡在哪条腿不必再翻作业页面），
半程读数不会被当成终值；未完成里若有 `status=queued` 的作业，追加
`；其中 N 个仍在排队（runner 未分配）`（批534，等容量不等于编译慢）；已收口但
无起止的 skipped 作业没有执行，不再计入"未完成"。ESP32 两腿实测 8–19 分钟而
`cargo_cache=hit`、`target=4.6G`，慢在编译量本身，故**不缓存 target 树**
（4.6 GB 上传下载净亏）也**不拆 job**（每个 job 要重编依赖，编译量翻倍）；耗时
异常（如突然 >30 分钟）从此每拍可见。

**红时作业级点名（2026-11-30 批440，批466 补取消作业）**：workflow 结论只说"这条腿红了"，
而作业列表匿名可读（job 日志仍要鉴权，本脚本不碰）。退出 1 时按红 run 各取一次
`runs/{id}/jobs`，打印 `RED-JOB <workflow>（head）：job <名> 红，失败步骤 <名>`
——定位从"哪条流水线"下探到"哪个 job/步骤"；**结论为 `cancelled` 的作业单列**
（`取消不是结论：runner 未获取或上游失败连带，均非本作业失败；须下一拍补覆盖`）
——runner 容量不足时 steps 为空，旧实现只收红结论，会把取消打印成"作业级未命中"；
具体是容量还是连带须看 check-run 注解，**不武断归因**。取数后按作业结论分类
（`--classify`，批471）：**红 run 的作业全是 `cancelled` 时改计未定（rc=2）**并打印
"覆盖未发生，须下一拍补覆盖"——外部容量不该记成产品红，但也绝不冒充绿。取数失败、
限额、响应不可解析或作业列表尚未更新都按"未定"附注，不改变巡检退出码（无法分类时
保守维持红）。该取数只在有红时发生，稳态不增匿名请求。**软取数失败可归因**
（批544）：`RED-JOB`/`CHIPS` 的取数失败行带 `curl rc=N` 或 `json`——红时也能
分清限流、网络与响应形状。

**红作业注解根因（2026-12-02 批588）**：`RED-JOB` 只到"哪个 job/步骤失败"，
具体错误行仍在 check-run 注解里（job 日志需鉴权，注解是唯一匿名读通道）。巡检对
真红作业逐个取 `check-runs/{job_id}/annotations`（每 run 上限 3 个作业，取消作业
不取），打印 `RED-HINT <workflow>（head）：job <名> 注解 <failure 原文>`；
GitHub 自带的 `Process completed with exit code N` 不算根因——跳过它取最长的一条
failure，多行压单行、截断 400 字符。取数失败打一行显形，**不反噬** `RED-JOB` 的
分类与巡检退出码。稳态无红时不增请求。

**五芯片具名腿覆盖（2026-12-01 批479）**：run 结论绿只证明"跑过的都绿"，不证明
"该跑的都跑了"——腿被 `if:`、改名或矩阵裁剪静默跳过时，platforms 仍是 success，
巡检与门禁一起读成绿。巡检取 platforms 最新一条 run 的 `jobs`（默认开，1 次请求；
`--no-chips` 仅供应急省限额），按显示名前缀逐条配五条具名腿
（`cross / 英特尔 / AMD`、`cross / 瑞芯微`、`cross / 进迭时空`、
`esp32-gates / ESP32（classic）`、`esp32-gates / ESP32-S3`，判据在
`ci_jobs.chip_legs`，批575 拆分）：齐则打印 `CHIPS  五芯片具名腿 5/5`，缺一条打印
`MISSING  <腿>`（不在 jobs 列表）或 `SKIPPED  <腿>`（在列表但 `conclusion=skipped`，
job 级条件跳过）并计未定（rc=2）——两种都是"没执行"；覆盖缺失既不是绿也不是
产品红；取数失败或
本分支未见 platforms run 同样计未定，绝不读成绿。**读数归属**（批537）：最新
platforms run 不在本地头时，`CHIPS` 行尾注 `（最新 run 在旧头 …，不代表本地头 …）`
——纯文档推送会合法跳过平台腿，覆盖由 `COVER` 按改动面判；这行只负责不让旧头的
5/5 冒充新头。**刚起的 run 作业尚未展开**时
（`status != completed` 且 jobs 列表为空，批530）打印
`CHIPS  五芯片具名腿尚未展开（run status=…，作业列表为空），覆盖未定`——"还没
展开"不是"腿没跑"，一次 pending 的 run 曾假报五条 MISSING。默认开而非 opt-in：
默认关的门等于不存在，本仓已有"加了检查但从不生效"的病形。

**周程活性与结论（2026-11-30 批421 立；2026-12-02 批570 补结论面，判据在
[lib/ci_sched.py](lib/ci_sched.py)）**：
`schedule:` 触发的流水线不跑不会有任何门变红——runs 列表里没有它，巡检按"本分支
无新 run"放过；GitHub 还会在仓库长期无活动后停用 schedule，失活是静默的。故对仓内
每个带 `schedule:` 的 workflow 取最新一条 run 作锚（从未跑过则以工作流入册日
`git log --diff-filter=A` 为锚），锚龄超过 `STALE_DAYS=14`（两倍周期间隔，含实测
5–6 小时调度延迟）即判失活、退出 2。
**结论面（批570 根因）**：周程取数本已拿到 `workflow_runs`，但旧判据只读
`created_at`——一条真红的周程 run 被连续推送挤出 20 条窗口后，coverage /
release-anon（不在每拍补取清单里）的结论就再没有任何判据消费，巡检把"上周边红了"
报成 `OK 周程 … 最近 run 7 天前`。现同一份响应里判 conclusion：`success` 在 OK 行
尾注 `结论 success`；`failure`/`timed_out`/`action_required`/`stale` 单列
`FAIL 周程 … 最新 run 真红` 并以退出码 3 交给巡检合流（→ 漂红 rc=1）；未收口与
`cancelled` 不是结论，打 `NOTE … 未定，不冒充绿` 并退 2；失活与红同时出现时红优先
（红比失活更具体）。结论面只对**巡检不逐拍覆盖**的周程开启（主脚本按
`GATE_WORKFLOWS` 置 `verdict:false`）：gate/hosts/platforms 的最新 run 已由漂红
判据逐拍判定，周程面重复判会把推送触发的在跑 run 渲染成"周程未收口"（首跑实测
抓到），故只判活性；无此标注的周程按 fail-closed 照判。周程以"天"为尺度，取数结果落
`$TMPDIR/rr3-ci-sched/` 缓存 30 分钟（批423：每拍重取是白烧匿名限额，实测巡检
与人工 curl 叠加会把 60 次/小时打满）；缓存键含 repo。**负结果短 TTL（批758）**：
缓存里最新 run 非 success（真红/未收口/无 run）时只信 5 分钟——周程恢复绿后巡检
不必再等满 30 分钟才改口（coverage 修复后实测过假红窗口）；success 结果仍按 30
分钟省配额。缓存与写入都先验形
（含 `workflow_runs` 列表，批552）：限流错误体不进缓存，坏缓存当场丢弃重取——
否则一次限流会被固化半小时，配额恢复后仍每拍报"周程取数失败"。`schedule` 探测
打空按 fail-closed 退出 2。自检覆盖（条数以 `--self-test` 输出为准）：边界 14 天
放行、15 天失活、无 run 新入册放行、无锚点 fail-closed、真红、未收口、取消、
失活且红时红优先、每拍门禁腿只判活性；随 `--self-test` 进 gate scripts 步。

**发布面结论（2026-12-02 批571，判据在 [lib/ci_release.py](lib/ci_release.py)）**：
publish 只由 `v*` 标签 / main / 手动触发，分支窗口永远看不到它；此前标签构建红
没有任何判据消费（release-anon 周程验证的是"已发布制品可匿名回读"——旧标签仍可
读，它不回答"这一次标签构建有没有成功"）。巡检每拍单独取 publish 最近一条 run
（不加 branch 过滤，一次请求；不做缓存——发布面时间敏感，刚打标签就要看到在跑/
红），判 conclusion：success 打 `REL  发布面 publish 最近 run（<event> @ <目标>）：
结论 success（head …，N 天前）`；真红打 `FAIL … 真红` 并以退出码 3 交给
`rr3_aux_merge`（→ 漂红 rc=1）；未收口/取消打 `NOTE … 未定`、无 run 按 fail-closed
计未定（rc=2）。`<目标>` 取 `head_branch`：标签推送时即标签名，手动触发时为分支。
自检覆盖（绿/真红/取消/未收口/无 run/形状坏）＋ CLI 两例随 `--self-test` 进 gate
scripts 步。

**为什么不是"取最近 N 条再按名分组"**（2026-11-30 批399 根因）：每拍推送产生
gate/integration/platforms 三条 run，连续几次推送就会把小时级的 buildroot run 挤出
窗口——实测 image job 仍 `in_progress` 时它已不在最近 10 条里，巡检报"全 OK"，
对最长最重的流水线失明。门禁流水线缺席窗口时按 workflow 补取，与推送次数无关；
新增 workflow 须同批加进脚本的 `WORKFLOWS` 清单，否则判据看不到它（漏列即静默
放过——self_test 的集合比对照守正是为此）。

匿名可读 runs 列表；job 日志需鉴权（403 已实证），脚本不碰。`GITHUB_TOKEN` 可选，
仅用于提高 API 限额。

**取数端点 → 期望形状（批662 对表；新增端点须在此登记）**：

| 取数函数 | 端点 | 期望形状 | 校验点 |
|---|---|---|---|
| `fetch_json`（硬） | `actions/runs?branch=/head_sha=`、`workflows/<名>/runs` | 含 `workflow_runs` 列表 | 窗口由 `ci-status.sh` 内联验形；周程结果写缓存前过 `rr3_runs_ok`；全局复核由 `--filter-branch` 解析兜底 |
| `fetch_json_soft`（软） | `actions/runs/<id>/jobs`（作业点名/五芯片/卡点） | 含 `jobs` 列表 | `rr3_json_shape <file> jobs`（缺省） |
| `fetch_json_soft`（软） | `check-runs/<id>/annotations`（RED-HINT） | **裸数组** | `rr3_json_shape <file> array`——调用侧必须显式声明；自检钉"调用侧传 array"（批662），mock 不再掩盖 |
| `fetch_runs_soft`（软） | `actions/runs?event=…`（发布面） | 含 `workflow_runs` 列表 | `rr3_runs_ok` |

规则：**软取数必须声明形状**（缺省 `jobs` 只为兼容旧调用）；新增端点先在此表
登记形状与校验点，再写调用——批661 的 annotations 就是"端点形状未登记、形状
校验只认一种"导致 RED-HINT 从未生效；自检若把取数层 mock 掉，必须同时断言
传下去的形状参数。

## 发布面齐套巡检入口：`lib/release-verify.sh`

[release-verify.sh](lib/release-verify.sh) 是发版后的**总账**（2026-11-27 批178）：
一条只读命令按 tag 核对五类 ghcr 制品——运行镜像三架构与 in-toto 证明面、固件九件、
distro 两件与 artifactType、OTA 六件（含 `keys/*.pub`）、buildroot 四件；缺件/不合规
逐项点名并打印 digest，不发写请求。`--classes` 供两条发布流水线分账（publish 核
image/firmware/distro，buildroot 核 ota/buildroot），默认五类给操作者做发版总检。
退出码：`0` 所选类别齐套 / `1` 缺件或不合规（远端明确 `not found` 也算缺件）/
`2` 用法错误或取数失败（401/403/网络——"看不到"不等于"没有"，按未定处理，不与缺件
混成同一结论）。`--with-signature` 追加 cosign keyless 验签（镜像总账/固件/distro，
身份约束与 runbook B.1 同源，缺 cosign 即退 2，不放宽）；platforms 周程腿已启用它，
公开签名匿名可验。`--tag auto` 取 registry 上
最新的正式 semver tag——周程用它，避免"VERSION 已 bump、tag 未推"的发布前窗口常红。
结尾输出"制品 digest 汇总表"（逐类 ref + digest），发版回执（runbook B.2）直接引用。
`--deep` 追加 distro 深检：从 registry 拉回 tar 再过 A10 契约（按 `any` 跳 commit 锚，
tag 真伪由签名背书），层名对不等于内容可装。
`--self-test` 用假 oras/manifest/cosign 夹具跑十八例（含类别过滤、缺件/未定分账、
签名、auto 取 tag、digest 表、深检三例、拼错即拒），在 gate 的 scripts 步实跑；
公开包可匿名回读，私有包需 ghcr 凭据（runbook B）。

## 构建失败归因入口：`log-digest.sh`

[log-digest.sh](lib/log-digest.sh) 是 CI 失败日志的**单点归因**（2026-11-17 立）：
信号提取（error/fatal/failed/…）→ 噪音过滤（`Error 1 (ignored)`、makeinfo 版本
提示、`pyerrors.h` 等不指向失败的命中）→ 单行 `::error` 注解 → 末段回显。
buildroot 轨的 `stage-build`/`br-defconfig`/`br-uboot`/`br-build`/`ota-build`
与 gate 轨的 `check.sh`/`supply`/`clippy`/`alsa`/`apt-alsa` 都用它，workflow
只传标题、日志路径与信号面（策略），正则不再逐 step 复制。
判据自检由 `--self-test` 给出（正例 + 缺日志/截断/回显/取首条四条负例），gate
流水线 `scripts` job 执法；自检走 `--plain`，不产生假注解。gate 的
check.sh / supply / clippy / alsa / ota-build 各步也用同一入口，`--head` 用于
"命令级错误在前、逐项 FAIL 在后"的日志（供给审计）。

### 失败归因速查（2026-12-01 批494 审计后立）

"卡住了先看哪一行"的单页入口；每一档都不需要凭据（job 日志匿名 403，注解是
唯一公开通道）。审计结论：integration 八个 job **全部**有归因（七条判据腿经
`guarded-run` → `log-digest`，`matrix` 出数腿自压 `title=matrix::` 末 4 条 FAIL），
buildroot 用 `log-digest`（`br-*`/`stage-build`/`ota-build`）与逐点 `::error`，
**无归因缺口**。

| 症状 | 先看哪一行 | 取数面 |
|---|---|---|
| 不知道哪条流水线红 | `ci-status.sh` 输出的 `OK / RUNNING / RED` 列表 | 巡检（匿名 runs 列表） |
| 知道流水线、不知哪个 job/步骤 | `RED-JOB  <workflow>（head）：job <名> 红，失败步骤 <名>` | 巡检（`runs/{id}/jobs`） |
| 知道 job、不知具体错误行 | `RED-HINT … job <名> 注解 <编译/断言原文>`（跳过通用退出行，多行压单行） | 巡检（`check-runs/{id}/annotations`） |
| job 被取消 | `RED-JOB … 被取消（取消不是结论…）`；全是取消则打印"覆盖未发生"并 rc=2；**恢复面写在末行**（批517，批519 改派生）：手动 dispatch 点名的流水线（名单＝带 `workflow_dispatch` 的门禁腿，dispatch 不走 paths 过滤），或下一次触达其路径的推送——纯文档推送不会触发带 `paths-ignore` 的那几条（现为 integration/platforms/hosts） | 同上 |
| 巡检自己取不到数 | `RATE  剩余 N/60` 或 `限额余量未知` | 窗口响应头（零额外请求） |
| 这拍莫名变慢 | `CACHE  9.76/10 GB（esp 8.64 / …）最旧未访问 N 天：<键>` ＋ 越 90% 的告警行 | 巡检（`/actions/caches`，匿名可读） |
| platforms 慢 | `SLOW  最慢腿 <名> N.N min`（run 未收口时带"另有 N 个作业未完成：<腿名…>"；有 queued 作业时再带"其中 N 个仍在排队"） | 同一份 jobs 响应 |
| 五芯片腿没跑 | `CHIPS  五芯片具名腿 N/5` ＋ `MISSING`/`SKIPPED` 行；run 刚起时打印"尚未展开（作业列表为空），覆盖未定"（批530，不是缺腿） | 同上 |
| integration 腿红 | `title=<腿>::` 的 `::error` 注解（`guarded-run` → `log-digest`，错误行＋3 行上下文，900 字符内） | check-run annotations |
| buildroot 红 | `title=br-*/stage-build/ota-build/dtb-*` 注解 | 同上 |
| 改镜像面漏 `[buildroot-full]` | `title=br-full-required`（附补法） | 同上 |
| 发布面缺件/签名 | `title=release-anon::匿名回读失败：…`（前 5 条 FAIL 压成一行） | 同上 |
| 稳态越界 | `title=sim-chain 实时性::…`（越界项＋实值，单行） | 同上 |
| 装机面漂移 | `verify-board-config` 的 DRIFT 行；脚本意外退出由 ERR trap 点名命令与行号 | job 输出/注解 |
| 不确定"这条腿有没有被判据覆盖" | `python3 rock3-tools/ci/audit/workflows_audit.py --root .`（自检 ＋ 真仓审计；条数以 `--self-test` 输出为准） | 本地，秒级 |

## unsafe 注释审计入口：`unsafe_audit.py`

[unsafe_audit.py](audit/unsafe_audit.py) 静态扫描 `rock3-base/`、`rock3-modules/`、`rock3-tools/` 的生产面
`.rs`（跳过测试路径），要求每个 `unsafe` 关键字上方有 `SAFETY` 前言（同一行或紧邻
注释段，到空行为止；`unsafe fn` 的 `/// # Safety` 调用方契约同权）。允许条数住
[unsafe-baseline.txt](baseline/unsafe-baseline.txt)，**只降不升**：新增未注释 unsafe 即红。
基线现为 **0**（Linux 目标面、esp32 板侧与 macaudio 开发面均已补前言）；gate 的
`scripts` job 先跑 `--self-test`（生产/测试/extern 三类扫描面各一条夹具）再执法。
`--report` 是**只读扩面报告**：单列测试路径未注释 unsafe 与生产面 `extern "C"`
声明缺 SAFETY 的清单，不计基线、不改退出码——扩面观察不制造假红，清理对象进下一批。
首份报告 6 处声明块（bridge `conn.rs`、rrd `ctl.rs`、pi `ports.rs`×2、ipc `excl.rs`、
macaudio `ffi.rs`）已逐块核对：调用点 SAFETY 全覆盖（生产面审计 0 即证），结论＝
**豁免**（声明面契约住调用点）；报告保留为信息项，新增声明块即须复核。

## 流水线结构审计入口：`workflows_audit.py`

[workflows_audit.py](audit/workflows_audit.py) 把 CI 自身的结构面纳入门禁（2026-11-17 立）：
每个 workflow 必须有顶层 `on:` 与 `concurrency:`、每个 job 必须有 `timeout-minutes:`、
第三方 `uses:` 必须命中 `ACTION_MATRIX`（`checkout@v7`、`upload-artifact@v7`、
`download-artifact@v8`、`cache@v5`、`setup-qemu@v4` 等）；本地 action（`./`）不查。
规则核按职责分三件（2026-11-24）：[workflow_common.py](audit/workflow_common.py) 文本切分、
[workflow_release.py](audit/workflow_release.py) 发布面/正式制品面、[workflow_rules.py](audit/workflow_rules.py)
结构面与入口；切法单点，两处规则不各写一套扫描。
**版本升级 = 显式改矩阵**，同一工作流两版 action 并存即红（首查抓到 ipct003 的
qemu v3 残留并修复）。**触发与依赖图**：`push:` 必须收窄到 `branches`/`tags`
（全分支推送会白烧 CI），`publish.yml` 必须由 tag 触发；job `needs` 不得指向
不存在的 job、不得成环。**新结构政策**（真源 = [ci-workflows.md](../../rock3-docs/docs-rock/process/ci-workflows.md)）：
`dtolnay/rust-toolchain` 必须 `with.toolchain: "1.100.0"`；`Swatinem/rust-cache`
必须带 `workspaces`，跨清单构建作业另须 `cache-all-crates: "true"`；每条 workflow
job 定义 ≤10；integration/platforms/hosts 的 push/PR 必须 `paths-ignore` 含 `rock3-docs/**`
与 `**.md`；publish 必须 `cancel-in-progress: false`。**五芯片覆盖**：platforms.yml
的 `cross-artifacts` 必须含英特尔/AMD `x86_64-unknown-linux-gnu`、瑞芯微
`aarch64-unknown-linux-musl`、进迭时空 `riscv64gc-unknown-linux-gnu` 三条腿，
`esp32-gates` 必须含 `esp32`/`esp32s3` 两腿；每腿的验证脚本（`periph-base-check.sh`
等）也按名钉住——腿在而步骤被删即"名存实亡"红；`riscv-image` 构建门（腿 +
`build-riscv-image.sh`）同样钉住。**权限与失败显形**：顶层
`permissions:` 必须存在、含 `contents: read`、不得 `write-all`；任何
`continue-on-error` 非 `false` 即红（掩码会把漂红巡检变成假绿）。`--self-test` 给
好例 + 缺并发/缺超时/版本漂移/needs 悬空/needs 成环/push 无范围/工具链未钉版/
缓存缺参/paths-ignore 缺失/publish 可取消/job 超限/continue-on-error/缺 permissions/
芯片矩阵缩水/芯片 job 缺失/芯片验证步骤缺失/riscv 镜像腿缺失/发布面缺腿/发布矩阵缺 arm64/
发布镜像冒烟缺失/门禁 job 缩水/固件缺 S3/制品面缺名/制品标签漏 v/匿名回读命令与周程被削/集成与门禁入口空转/覆盖率入口被削等断言族（条数以 `--self-test` 输出为准），gate 的 `scripts` job
先自检后执法。
**作业覆盖契约**：gate / integration / platforms / publish / buildroot / coverage /
release-anon 的 job 名全部按 `REQUIRED_JOBS` 钉住（删名即红、整文件删也红，改名须同批
评审）；coverage 两腿的**覆盖率入口**按名钉住（`cargo llvm-cov` 被换掉 = 数据静默
消失，upload-artifact 默认只在缺文件时告警）；gate 主线各 job 的**判据入口**也按名钉住（conventions→`check.sh`、
supply→`supply-audit.sh --strict`、ota-bundle→`ota-bundle.sh`、scripts→逐件自检（`GATE_STEPS` 表）、
release/alsa 的 cargo 判据——入口被换掉即红，整套门禁不得空转）；集成腿的**验证脚本**按名钉住（distro-smoke / install-smoke / ota-sign /
rk3566-onboard / buildroot-assembly / sim-assemble / sim-chain——step 换成 echo 即红）；`release-anon` 的**命令**也按判据钉住（必须复用 `release-verify.sh`、带
`--with-signature`、`--tag auto`、`--classes image,firmware`——只删类别或改固定 tag
等于公开面覆盖静默消失）；发布面完整性：`publish.yml` 必须有 build / build-riscv64 / merge / firmware /
distro-bundle 五条产出腿与 release-verify 总账腿；build 矩阵必须
含 amd64/arm64 原生腿与 `ubuntu-24.04-arm`；build 必须走 `stage-image.sh` 与
`image-smoke.sh file|run`（发布镜像按装机面验证）；build-riscv64 必须复用
`build-riscv-image.sh` 并推送；merge 必须等两条构建腿、合并命令含三架构单镜像并
对合并清单跑 `image-smoke.sh file`；
firmware 必须带 `packages: write`、推 `rockrobot3-firmware`，且 S3 目标
（`xtensa-esp32s3-espidf` + `MCU=esp32s3` + `esp32s3` feature）与双 ELF 资产按名
钉住——双芯片发布面不得缩成单芯片，发布路径不得分叉。**制品托管**：`buildroot.yml` 的 `release` 腿必须 tag 门、
登录 ghcr、带 `packages: write`，并以 oras 推 `rockrobot3-ota` 与
`rockrobot3-buildroot`——正式制品只发 release asset 不算托管完成；两包标签口径必须
`v<VER>`（v0.0.8 首发曾漏 v 推成 `0.0.8`，现由审计当场拦）。

## 发布/部署面清单对拍：`release_sets.py`

[release_sets.py](audit/release_sets.py)（2026-11-28 批250 立）只核一件事：模块清单
在四处写法里是否同一集合——仓内真值 `rock3-modules/rr3-*/module.toml`
（[runtime-members.sh](lib/runtime-members.sh) 派生）、发布策略
（`workflow_release.PUBLISH_MODULES` 与 `publish.yml` 构建循环）、镜像面
（`stage-image.sh` 两处装机循环、`image-smoke.sh` 起齐循环与计数阈值）、板侧包
（`pack-bundle.sh` / `pack-arm64.sh` 必须派生并保留 brain 例外，出现字面量清单即红）；
并核真值面成对——`rock3-modules/rr3-*` 的 `Cargo.toml` 与 `module.toml` 缺一即点名。
判据是**集合相等**而非包含：新增模块不入选发布集必须显式改策略，不许默默漏件。
`python3 rock3-tools/ci/audit/release_sets.py [--root DIR]`；`--self-test` 给正例与负例族
（条数以输出为准）。
门位：check.sh ⑰（本地与 gate `conventions` 同源执法），自检与即时执法另在 gate
`scripts` job 跑一遍（不编译，秒级），失败归因不再混进度量门。

## 镜像面三源对表：`image_scope.py`

[image_scope.py](audit/image_scope.py)（2026-12-01 批480/481 立）核镜像面的三份
事实源同集：**触发面**（`buildroot.yml` 的 `push.paths`）、**判定面**
（`buildroot-scope.sh` 的 `rr3_scope_hit` 正则）、**消费面**（`buildroot.yml` 各 job
真实引用的脚本，注释行不计）。为什么需要：前两份手工维护（脚本注释写着"两处同改"），
漂移后果不对称——**paths 少一项 = 该路径改动既不触发 buildroot、也不跑 scope 判定**，
漏标记完全静默（批350 run `46179219176` 只跑 dtb 仍 success 的假绿形态换层复发）。
判据是集合差：paths 与 scope 双向、引用面正向（引用 − paths − 豁免表）；
scope 侧的正则分组（`release-(tag|verify)\.sh`）先展开成字面量再比，任一侧解析为空
即 fail-closed。豁免表 `REF_EXEMPT` 必须带理由：`log-digest.sh`（只做失败归因、
不改镜像字节也不参与判据，批458）与 `buildroot-scope.sh`（准入判据只决定是否跑
镜像、不改镜像字节；七例自检由 gate `scripts` 每次跑，批557 移出触发面）。
门位：`workflows_audit.py --root .`
在 gate `scripts` job（gate 全量触发，改任何一边都当场红）；本脚本自身**没有**
`--self-test`，判据负例（paths 多、scope 多、引用漏列三类）住
[workflows_audit_selftest.py](audit/workflows_audit_selftest.py)，随同一 job 跑。

## 平台覆盖矩阵（2026-11-17 首立，按 workflow 事实源抄录）

"每个芯片平台都在流水线里验证"的对照表（**结构真源** =
[`rock3-docs/process/ci-workflows.md`](../../rock3-docs/docs-rock/process/ci-workflows.md)；本表只映射"哪个平台
被哪条腿覆盖"）。**编译腿**只证明目标 ISA 能构建，**执行腿**才证明产物在目标环境
跑得起来；两者都缺的格子必须如实留空。

| 平台 | 编译/构建腿 | 目标环境执行 | 契约字节面 | 发布制品 | 缺口（不冒领） |
|---|---|---|---|---|---|
| 英特尔 / AMD（x86_64） | gate + integration 全量；`cross` x86_64 | 原生直跑 `rrd` / `rr3-ctl` | `ipct003_dump` golden | `publish` linux/amd64 镜像 | 工控真板未上（A 轨） |
| 瑞芯微 RK3566/RK3588（aarch64） | `cross` aarch64-musl 七件；`buildroot` 全量镜像（aarch64） | alpine arm64 容器真跑 | 容器内 `ipct003_dump` golden | buildroot 镜像 artifact；`publish` linux/arm64 | 实烧/串口 shell 不在 CI |
| 进迭时空 K1/K3（riscv64） | `cross` riscv64-gnu 七件；`riscv-image` QEMU 构建门 | `qemu-riscv64` 真跑 | qemu 内 golden 对拍（第 5 路编译期 const 已接） | `publish` linux/riscv64（并入三架构清单） | 真板环境缺（上板归板批次） |
| ESP32（classic） | `esp32-gates`：periph-base ＋ `esp32-classic-aux`：uart-echo / espidf-std / 哨兵 / act-sense（批511 拆腿、批728 再平衡） | **无运行腿**（xtensa 无 qemu，运行归真板） | 编译期 const + `ipct003` 第④路 | tag release 固件 ELF（`firmware` job） | 真板运行证据不在 CI |
| ESP32-S3 | `esp32-gates`：periph-base S3 / act-sense S3 | **无运行腿** | xtensa 编译期 | tag release 固件 ELF（`firmware` 双芯片 + ghcr） | 真板运行证据不在 CI |
| 宿主 Windows x86_64 | `hosts.yml` / `host-windows`：workspace check + test；独立工程中性子集（`cli/rr3-mkmod` / `cli/rr3-codegen` / `cli/rr3-ctl` / `cli/rr3-pack`） | 原生 | 由测试面覆盖 | — | 依赖 UDS/termios/HAL 实现面的独立工程按平台缺省排除（理由在缺口④） |
| 宿主 macOS | `hosts.yml` / `host-macos`：workspace 全量测试 + 独立工程测试（单腿串行，续轮二十五合并；批518 起独立成册，macOS 执行位争用不再染红 platforms） | 原生 | 由测试面覆盖 | — | esp 条件工程按门禁口径排除 |

**已知缺口两条**（下一轮补腿对象，不冒充已覆盖）：① 三块真板（esp32 / rock3 /
spacemit）的运行证据不属 CI 能力，归板上批次；② Windows 独立工程门**部分收口**
（续轮十六起，续轮十八扩面）：
已覆盖 4 个可跨平台编译的工程（`rock3-tools/cli/rr3-mkmod` / `rock3-tools/cli/rr3-codegen` /
`rock3-tools/cli/rr3-ctl` / `rock3-tools/cli/rr3-pack`，Unix 专属动作各自 `cfg` 门控；rrctl 的 UDS
查询在非 Unix 如实返回"仅 Unix 可用"）；
`rock3-tools/harness/rr3-sentinel-harness` 依赖 `rr_ipc::transport::uart`（仅 linux/macos 编译，
raw termios），`rock3-base/ota/rr3-ota-ctl` 依赖 `rr-ota::bootenv`（模块实现按 `cfg(unix)`
收口，CLI 子命令尚无非 Unix 分支），`rock3-modules/*`、`rock3-tools/sim/rr3-sim`、`rock3-tools/services/rr3-bridge`
等依赖 UDS 或 HAL 实现面，按平台缺省不纳入 Windows 腿——纳入前先要它们各自具备
非 Unix 编译面。

## 点验矩阵出数入口：`matrix.sh`

[matrix.sh](platform/matrix.sh) 不改判据、只出数（0.0.5 批K H3/C12/C11）：按 architecture §12.6
七列（①字节契约 ②机制核编译面 ③供给自证 ④描述符装载 ⑤安全核生效 ⑥生命周期
⑦时序达标）把"本环境实跑了什么"记成一行矩阵，每行带环境指纹三件套（载体/镜像
+ `rustc -Vv` + 目标三元组）。`--strict` 口径下 SKIP/无载体计未跑、不放行（退 2）；
人工实测走 `--manual <列号> --evidence <仓内证据文件>` 回填（证据三样：环境指纹/
采样窗口与样本数/原始数据，缺一判证据不足；手测行不覆盖自动 FAIL 格）。
判据唯一真源仍是本目录各 `*.sh` 脚本，矩阵只是出数入口。

**CI 接线（0.0.5 批M MC-10 L-1）**：本脚本此前**无任何调用方**（不在 `check.sh`、不在任何工作流里），
0.0.5 批M 起由 `.github/workflows/integration.yml` 的 `matrix` job（ubuntu-latest）调用——**非 `--strict`**
（⑦ 时序达标无固定载体，默认口径如实记"未跑"、退 0；出现 FAIL 列才退 1），产出**人工搬进**
`rock3-docs/status.md` 矩阵行。出数 ≠ 判据：判据真源仍 `check.sh` 全步 + 本目录各专用门。
