# Bowero 跨平台插件系统设计

本设计以 M1 `0.1.0` 候选版为基线。已落地的部分包括 Go v2 插件模板与共用协议验证、桌面本机 Runtime 的进程监督接口，以及自托管 HTTPS 网关、分页记录读取和远程 SDK 接入。各平台的候选版证据见 [M1 验收记录](../milestones/m1/verification.md)。

## 目标与范围

让同一种 Source 能力在不同宿主上保持一致的数据契约，并让开发者用 Go、Node.js、Rust 或其他语言编写可独立分发的 Source Plugin。CLI 继续操作当前机器。桌面 App 可选择由本机 Runtime 运行 Pipeline 或连接服务端。移动 App 可连接服务端读取结果，也可用随 App 编译的适配器采集设备数据。

首版服务端以自托管、单信任域为范围。第三方目录、任意代码在线安装、多租户调度、HA 和 WASM 分别在有明确需求时评审。远程配置编辑、插件安装与设备数据上传各自需要授权模型，本设计的首批服务端接口覆盖已部署 Pipeline 的管理和读取。

## M1 实现基线

| 能力 | 仓库已支持 | 主要入口 |
| --- | --- | --- |
| 共享 Runtime | CLI 与 Rust Embedded 共用配置、注册、生命周期、受理和交付。一个 `bowero serve` 管理一条本机已加载的 Pipeline | [CLI](../../crates/cli/src/main.rs) · [Runtime](../../crates/runtime/src/engine.rs) · [Embedded 示例](../../crates/runtime/examples/embedded.rs) |
| 内置与原生注册 | 内置 Source 通过 Registry 配置。Rust 宿主可以另外注册 Source、Processor 和 Sink | [Registry 与 SourceContext](../../crates/runtime/src/components.rs) · [原生扩展测试](../../crates/runtime/tests/native_plugins.rs) |
| 独立进程插件 | Pipeline 以 `type: external` 引用 `plugin.yaml`。Runtime 启动清单声明的程序，通过 stdin/stdout 交换逐行 JSON-RPC。v1 支持 Source 和 Sink，v2 提供 Source 主动提交及逐条持久受理结果。持续运行的 Source 遇插件退出或超时时已有重试路径 | [进程宿主](../../crates/runtime/src/plugins.rs) · [Runtime 重试](../../crates/runtime/src/engine.rs) · [协议](../../protocol/README.md) · [Python v1 示例](../../examples/plugins/pipeline.yaml) |
| 官方 Source | 9 种可独立安装，6 种同时内置。官方清单用参数选择同一个 Rust 插件执行器中的 Source，采集逻辑复用 Runtime 的实现 | [官方 Telegram 清单](../../examples/official/telegram_bot/plugin.yaml) · [官方执行器](../../crates/cli/src/bin/bowero-source-plugin.rs) · [打包脚本](../../scripts/package-source-plugins.sh) |
| 客户端 SDK | Go、Node.js 和 Python 支持本机回环 HTTP 与显式的远程 HTTPS 模式，可查询状态、启停 Pipeline 和分页读取记录。Rust SDK 提供嵌入和注册接口 | [Go SDK](../../sdks/go/README.md) · [Node.js SDK](../../sdks/node/README.md) · [Python SDK](../../sdks/python/README.md) · [控制接口](runtime-spec.md#standalone-控制-api-与-sdk) |
| 平台验收 | macOS arm64、Linux x86_64 候选 Runtime 和各 9 个插件包已通过工程验收。Linux 上的 Telegram 真实联调、公开安装复验仍待完成 | [CI 平台矩阵](../../.github/workflows/ci.yml) · [M1 验收记录](../milestones/m1/verification.md) |

## 部署方式

```text
CLI ─────────────────────────────► 当前机器上的 Runtime
桌面 App（本地）── 回环 HTTP ─────► App 启动的本机 Runtime
桌面 App（服务端）─ HTTPS ──┐
移动 App（服务端）─ HTTPS ──┼────► 服务端入口 ──► 服务端 Runtime
Go / Node.js / Python ───────┘             └────► 可查询的记录存储
移动 App（本地）── 原生接口 ─────► App 内嵌 Runtime

本机与服务端 Runtime ── 本机 stdio ──► 安装在宿主上的进程插件
移动端内嵌 Runtime ───── 进程内调用 ──► 随 App 编译的原生适配器
```

| 宿主 | 本地运行 | 服务端连接 |
| --- | --- | --- |
| CLI | 操作当前机器的 Pipeline、插件与状态。在 Linux 服务器上安装 CLI，同样可以启动服务端 Runtime | 远程部署由服务器运维工具完成 |
| macOS、Linux 桌面 App | 启动随包分发的 `bowero`，走本机控制接口。匹配目标平台和架构后加载本机插件 | 使用 HTTPS 连接服务端，读取授权范围内的 Pipeline 和数据 |
| Windows 桌面 App | 目标与 macOS、Linux 相同。当前路径和文件标识、权限与测试含 Unix 专用实现，需完成移植和独立打包验收 | 可先独立交付，通过 HTTPS 获取服务端数据 |
| iOS、Android App | 随 App 编译的设备适配器接入内嵌 Runtime，例如用户选取文件后离线导入 | 读取服务端长期采集的结果，按需缓存并断线续读 |
| Rust 应用 | 直接嵌入 Runtime 并注册原生组件。支持进程插件的平台也可以加载 `type: external` | 应用需要远端能力时使用服务端接口 |

桌面 App 以显式连接目标区分本机与服务端。两种连接可以保存在同一个 App 中，当前目标决定状态、操作和数据归属。按连接目标、账号和 Pipeline 隔离缓存，远端断开时保留当前连接最后一次读取的结果并标记连接状态。

```text
连接列表
  本地电脑
> 团队服务器  https://bowero.example

团队服务器 / Personal Activity
  Pipeline 运行中 · 最近同步 14:32
```

本地桌面宿主负责管理子进程就绪、停止和退出。以 `bowero serve ... --listen 127.0.0.1:0 --no-start --supervised` 启动，向子进程提供随机控制令牌并持有 stdin 写端，从 stdout 读取包含实际监听地址的一行就绪 JSON。关闭 stdin 会触发优雅停机并释放状态锁。用户退出 App 后仍要持续运行的采集交给服务端或独立系统服务。

移动端按有限、可取消的任务运行。首个场景是用户选取文件后导入，App 负责权限和文件访问，并保留可供续跑的输入。iOS 由系统分配后台时间，Android 按需通过 WorkManager 调度。适配器随 App 发布。常驻 Bot 轮询、外部 Webhook 和持续消费消息队列放在服务端。 [Apple App Review Guidelines §2.5](https://developer.apple.com/app-store/review/guidelines/#software-requirements) · [Apple 后台任务](https://developer.apple.com/documentation/UIKit/using-background-tasks-to-update-your-app?changes=_1) · [Android WorkManager](https://developer.android.com/develop/background-work/background-tasks/persistent) · [Android 动态代码加载](https://developer.android.com/privacy-and-security/risks/dynamic-code-loading)

## 插件契约

**统一行为，按平台加载。** 进程插件走现有 v2 JSON-RPC。原生扩展通过 Rust `Registry` 和 `SourceContext` 接入。移动端桥接只暴露首个场景需要的操作，包括加载、执行有限任务、查询状态和取消。设备权限、用户选取的文件和 Keychain／Keystore 由 App 宿主管理。两个执行形态使用同一组受理和恢复用例。 [Runtime 插件契约](runtime-spec.md#插件与宿主契约)

| 职责 | 契约 |
| --- | --- |
| Source | 读取或接收上游数据，提供稳定的 `external_id`、数据类型、载荷和可选 cursor。需要确认上游时，等 `source.accept` 持久受理成功后再确认 |
| Runtime | 按 Pipeline、Source Instance 和外部 ID 生成记录 ID。在同一事务中持久受理、推进本次提交的 checkpoint 并写入交付任务。相同记录重放按幂等处理，身份相同但业务内容冲突时报告错误 |
| Sink | 完成持久写入后确认。以稳定的 `delivery_id` 或记录 ID 实现幂等。Runtime 对未确认的交付按现有策略重试 |
| 宿主 | 选择实现和运行平台，注入凭据，控制启停与取消，管理状态目录及部署版本 |

外部插件以当前的 `plugin.yaml` 与可执行入口交付。清单记录 Source Type、角色、插件版本、协议版本、启动入口、配置字段和凭据声明。目标平台、Runtime 兼容范围和归档校验和由发布资产说明或部署清单承载。M1 的清单使用严格字段校验，新版本的分发元数据应由独立文件承载，或随清单版本一起演进。 [当前清单校验](../../crates/runtime/src/plugins.rs) · [官方打包](../../scripts/package-source-plugins.sh)

Source Type 表示采集能力，Source Instance 表示 Pipeline 内有独立进度的配置。插件包版本、协议版本和 DataRecord 版本各自描述一层兼容关系。插件升级或内置与外部形态切换时，保持实例名、记录标识和 cursor 语义兼容。切换前用旧部署执行优雅停机，确认待投递和需人工处理的任务都已清空，再备份状态。同一个 Bot 或同一上游消费位置只保留一个活跃消费者。兼容版本的回滚复用当前状态，包括切换后已推进的 checkpoint。跨机器迁移须作为单独的停机、转移和恢复操作验证。上游账号、消费位置或记录标识规则发生不兼容变化时，使用新 Source Instance。 [领域词汇](../../GLOSSARY.md) · [状态与配置契约](runtime-spec.md#datarecord-与配置)

Go 和 Node.js 的控制 SDK 负责操作 Runtime。编写插件以协议、模板和共享测试样本为入口。[Go v2 示例](../../examples/plugins/go_source/) 和 Rust 官方 JSONL 插件共用一组测试。保留 Python v1 Source 与 Sink 示例。Node.js 及后续语言出现多处重复实现时，再从经过验证的行为提炼语言封装。

## 服务端接口与数据归属

服务端入口部署在同机 Runtime 前。它终止 HTTPS，验证调用方身份和权限，只转发允许的操作。Runtime 仍通过回环地址提供控制接口，控制令牌由服务端入口持有。服务端首个版本针对管理员预先部署的一条 Pipeline，把状态查看、启停操作和数据读取作为独立授权。控制操作沿用现有启停与状态语义，收到 `202` 后查询最终状态。Go、Node.js 和 App 使用显式的远程连接入口。本机 SDK 构造方法保留当前回环约束。需要从互联网接收 Webhook 时，通过单独的输入地址、鉴权与限流接入。 [现有 Standalone 控制接口](runtime-spec.md#standalone-控制-api-与-sdk)

[自托管网关示例](../../examples/server/) 提供状态令牌、操作令牌和可选的记录读取令牌。Go 使用 `bowero.Connect`，Node.js 和 Python 使用 `Client.connect()`。远程服务地址使用 HTTPS。

记录读取使用显式选中的 SQLite Sink。通过 `bowero serve --records-sink NAME` 开启 `GET /v1/records`，由限制范围的令牌授权。SQLite Sink 在同一事务中保存记录和读取序列。客户端持久保存一页记录及 `next_cursor` 后再请求下一页，重放按记录 ID 幂等处理。游标失效时返回 `410 record_cursor_expired`，客户端从授权数据范围重新建立视图。Runtime 的内部交付库可以释放已交付的载荷，历史读取以查询存储的保留期为准。 [自托管网关示例](../../examples/server/README.md#read-records) · [持久受理与交付](runtime-spec.md#持久受理与交付) · [查询与订阅里程碑](../planning/roadmap.md)

服务端运行的插件使用服务端配置、凭据和状态目录。本地主机或 App 内嵌 Runtime 持有各自的本地状态。客户端读取游标和 Source 读取上游的 checkpoint 各自独立，手机重连无需移动或重置 Source 的进度。本地设备记录同步到服务端属于独立的数据写入能力，需明确授权、重试和删除语义。

插件程序按宿主权限执行。宿主清理继承的环境并只传递配置需要的凭据。进程隔离主要用于生命周期与异常处理，文件系统与网络访问限制由操作系统账号或容器执行。部署版本由管理员选择，并在上线前核对平台、协议与归档完整性。分发凭据、远程客户端身份和第三方账号凭据分别管理。 [现有插件启动行为](../../crates/runtime/src/plugins.rs)

## 交付顺序与验收

每一步可单独交付。沿用现有 M1 验收矩阵，服务端读取按 M3 目标推进，第三方目录按 M4 进入条件推进。 [阶段路线图](../planning/roadmap.md)

本轮交付覆盖插件契约、桌面宿主的进程接口，以及服务端控制和读取。桌面 App 安装包、Windows 本机 Runtime、Swift／Kotlin App 与签名真机验收属于应用平台交付。

| 阶段 | 交付 | 完成条件 |
| --- | --- | --- |
| 1. 插件契约基线 | Go v2 Source 模板，Rust 与 Go 共用的可复现协议测试 | CLI 与 Rust Embedded 能加载解包后独立运行的模板。握手失败、坏帧、取消、容量不足、提交前后断连、重启续跑和重复受理均有证据。Python v1 Source/Sink 和 9 个官方包继续通过回归 |
| 2. 桌面本机模式 | macOS arm64、Linux x86_64 App 通过随包 CLI 运行本机 Pipeline。Windows 本机支持作为独立平台交付 | 安装包在干净机器离线导入，能恢复已有状态，重复导入无新增记录。验证端口冲突、退出清理和强退恢复。Windows 另覆盖文件锁、路径与文件身份检查、凭据权限和 `.exe` 启动 |
| 3. 服务端控制 | 一个 Linux 自托管实例，桌面 App 和 Go／Node.js 可远程查看状态和启停 | HTTPS 可用，未授权调用失败，本地控制令牌由服务端持有。插件异常退出后按已提交 checkpoint 恢复。验证原配置重启可恢复待投递记录，带积压时拦截配置绑定变更，排空后切回兼容版本可沿用 checkpoint |
| 4. 服务端记录读取 | 一个带分页续读的查询存储，桌面和移动 App 能读取授权 Pipeline 的记录 | 手机锁屏或断线时服务端继续采集。重连后从客户端续读位置恢复，重复页不产生重复记录，越权访问失败，过期游标能重新同步 |
| 5. 移动端本地采集 | 用同一个有限文件导入场景先验证 Swift 真机，再验证 Kotlin 真机 | 离线可导入。权限拒绝、系统取消、强退和进程重建后，已受理记录可读，剩余记录可续跑。两个平台各自通过签名包验收 |

可用现有测试复核基线。真实服务、Windows 和移动真机需要分别保存平台验收证据。

```bash
cargo test --locked --workspace
cargo test --locked -p bowero-runtime --test native_plugins
cargo test --locked -p bowero --test official_sources
cargo build --locked -p bowero
cargo build --locked -p bowero-runtime --example embedded
python3 scripts/verify-source-protocol.py target/debug/bowero target/debug/examples/embedded target/debug/bowero-source-plugin
BOWERO_BIN="$PWD/target/debug/bowero" go -C examples/server test ./...
BOWERO_BIN="$PWD/target/debug/bowero" go -C sdks/go test ./...
BOWERO_BIN="$PWD/target/debug/bowero" npm --prefix sdks/node test
```

产品假设是允许持续在线的 Source 在用户或团队的服务端运行。完全离线的部署可使用本机、设备内采集和系统允许的后台执行。服务端所需凭据由部署方保管，例如 Telegram 验收使用专用 Bot Token，服务端集成验收使用具有对应测试权限的调用方凭据。移动文件导入只需要用户授予文件访问权限。
