# M1 实施与验收记录

目标发布版为 `0.1.0`。九种官方 Source 已进入本地候选。下表记录已取得的证据和各项尚待完成的发布验收。完整通过条件见 [M1 实施与验收](execution.md)。

各 Source 的操作步骤及后续真实服务验收见 [Source 接入与待验证清单](../../guides/source-onboarding.md)。

2026-11-29，M1 `0.1.0` 候选版通过工程验收。2026-12-01，GitHub Release 公开安装复验完成。当前发布范围为 GitHub Release 的 Runtime 与九种官方 Source 安装包。Linux Telegram 真实联调和开发者试用仍作为后续事项。Go Module、npm Registry 和 Python 包的公开发布暂缓。 [M1 签收条件](execution.md#m1-签收条件) · [公开 Release](https://github.com/kingiol/Bowero/releases/tag/v0.1.0)

公开 Release 复验使用 GitHub Release `v0.1.0` 的 20 个 Runtime 与 Source 归档及对应 SHA-256 文件。macOS arm64 和 Linux x86_64 归档的校验和全部通过。macOS Runtime 从公开归档执行 `--version`、`validate` 和离线 `run --once`，SQLite 中得到三条记录。9 个 macOS 官方 Source 包解包后，使用脱敏 fixture 凭据完成配置校验，全部通过。M1.1 的 RSS/Atom、IMAP、Discord 和 GitLab 增量未上传到 `v0.1.0` Release。

候选代码为 `66ad5c2`。macOS arm64 和断网 Ubuntu 22.04 x86_64 各通过 30 项 Rust 自动测试，并从同一提交重建 Runtime 和九种官方插件，运行各自的独立解包验证。macOS 和 Debian 12 分别从候选 Runtime 归档通过 Quickstart、状态重跑与版本保护测试。两平台在仓库外按候选版本安装 Go 和 Node.js SDK，分别驱动同版 Runtime 向两个 Sink 写入同样的三条预期记录。Rust Embedded 源码归档重新打包并校验。两个平台的 Runtime、18 个插件、npm 包和 Rust 源码包共 22 个归档已核对 SHA-256。本机产物位于 `.state/m1-candidate-66ad5c2/`。托管 CI 的已验证提交为 `844bced`。 [双平台 CI](https://github.com/kingiol/Bowero/actions/runs/46216725858)

个人活动 Pipeline 的五种 Source 已通过配置校验。本地运行其中的 JSONL 与 Webhook，用同一状态目录从 CLI 切换到 Rust Embedded。重复发送相同 Webhook 请求只产生一条记录，切换后仍能接收新的事件。JSONL 与 SQLite 的五条记录完整一致。 [个人活动 Pipeline 示例](../../../examples/live/README.md#personal-activity-pipeline)

| 验收 | 当前证据 | 后续证据 |
| --- | --- | --- |
| A01 双入口与重跑 | macOS 上实际运行 CLI 和 Rust Embedded，各产生三条 JSONL 和 SQLite 记录。记录 ID、来源和载荷一致。相同状态重跑不增加行数。Linux x86_64 断网容器中重新运行发行包与 Embedded 示例，记录仍一致，重跑后每个目的地仍是三条。 |  |
| A02 受理事务边界 | 子进程在受理前、提交后分别被终止。重开 SQLite 检查 checkpoint 和待投递记录。事务故障以 SQLite 触发器验证回滚。 | 实际 Gmail 与 Telegram 的来源侧恢复另见 A06、A12。 |
| A03 目的地恢复 | JSONL 损坏触发独立失败，SQLite 正常提交。修复与重试只补 JSONL。模拟写入成功未记录台账时，JSONL 可重复同 ID。真实外部 Sink 在写入后、返回 ACK 前被强停，重启得到三条唯一结果。 |  |
| A04 容量保护 | 小容量状态库与 Webhook 同时验证回压、`503` / `Retry-After`、重复请求确认和容量恢复。持久化失败测试验证 checkpoint 不推进。 |  |
| A05 配置与状态锁 | 真实 CLI 验证输出路径冲突、缺少凭据、状态目录争用和带积压时变更目的地。回归测试保留一个锁文件描述符副本，确认 Runtime 关闭 SQLite 后仍能立即重新打开状态。另覆盖 Pipeline 文件相同但输出软链接改指、插件清单变更，以及输入输出共用硬链接。用旧 Linux 候选生成积压后，新候选保留账本并恢复投递。模拟较新的状态库被拒绝时返回 `state_version`，数据库字节保持一致。版本 `0` 升到 `1` 保留检查点、三条记录和六笔已确认投递。插件与 SDK 错误使用脱敏码。 |  |
| A06 Telegram、GitHub、Webhook | macOS arm64 的 CLI 和 Rust Embedded 各自从真实 Telegram Bot 收取三条独立标记消息。每组用同一状态目录从内置 Source 切换到独立解包的官方插件再切回，每次 offset 都推进，SQLite 中三条各出现一次。模拟 Bot API 覆盖持久确认前后的 offset 边界。已从真实 GitHub 公共仓库读取 Issue，分页模拟确认限流后继续重试同一页并过滤 PR。真实本机 Webhook 覆盖 401、400、202 和 409。 |  |
| A07 JetStream | 本机真实 NATS Server 2.11.9。测试先取一条且不 ACK，再启动 Runtime，确认 broker 重投，最终输出三个唯一 ID。 |  |
| A08 插件 | 仓库外 Python Source 与 Sink 在 CLI 和 Embedded 均运行，切换宿主并复用状态目录后保持三条输出。覆盖版本不兼容、非法 JSON-RPC、握手超时和异常进程恢复。独立 Rust 项目从 `bowero-runtime` 源码包接入原生 Source、Processor 和 Sink，核验两个 Source 实例独立、转换和过滤结果一致、重启后两处目的地均无重复。另用含许可证的同版源码包构建 16 行独立宿主，实测处理三条记录、响应 Ctrl+C 正常关闭、CLI 复用同一状态后无重复。 |  |
| A09 平台发布包 | 提交 `844bced` 的 macOS 15 arm64 与 Ubuntu 22.04 x86_64 托管 CI 均通过。候选包完成双平台 Runtime、官方插件、CLI、Embedded 和 SDK 验收。正式 `v0.1.0` Release 的 Runtime 与 18 个 Source 归档及 SHA-256 已从公开地址下载并校验。 |  |
| A10 开发者试用 | 两平台发行包均包含 Quickstart 和可改写的外部插件模板。2026-12-01 使用公开 `v0.1.0` macOS arm64 Runtime，在干净临时目录启动控制 API，Go、Node.js 和 Python Demo 分别完成启动、等待三条记录、读取记录和停止，SQLite 最终保持三条记录。 | 记录三位外部开发者的首条数据、插件接入和七天复用结果。 |
| A11 双 SDK | Go 和 Node.js 各自驱动真实 Standalone 与外部插件。覆盖重复启停、鉴权、取消、两个目的地中的三条记录和 SQLite 核对。另在 Go 1.23.12 与 Node.js 22 验证。 |  |
| A12 Gmail | macOS arm64 用真实 Desktop OAuth 授权及两个标记邮件，通过候选包的 `official_gmail` 联调。内置 Source 首次导入并保存 checkpoint，停机收件后由官方插件从同一状态同步增量。切回内置 Source 后两封邮件各有一条记录，与独立插件扫描的记录一致。本地模拟继续覆盖令牌刷新、失效游标重同步和授权撤销。 | 公开安装包复验见 A17。 |
| A13 公开安装 | `scripts/verify-public-sdks.py --candidate-ref` 从浅克隆的同一提交制作候选包。仓库外项目通过本地 Go Module Proxy 安装 `v0.1.0`，通过 npm 从 tarball 安装 `@bowero/sdk@0.1.0`。两包都含许可证，公开 TypeScript 声明通过 strict 编译。macOS arm64 和断网 Ubuntu 22.04 x86_64 的最新候选均通过内容核对。Ubuntu 使用 Go 1.23.12 和 Node.js 22，两套 SDK 各自驱动解包的 Runtime，两个目的地收到相同的三条预期记录。含错误载荷或两个目的地内容不一致的 3 行结果均会被拒绝。Go 模块路径已从公开 Go Module Proxy 实测，公开伪版本 `v0.0.0-20261128134905-e6d458d2b3a0` 通过校验和验证并完成 Pipeline。保留的 npm tarball 通过 SHA-256 校验和离线发布预演。 | 按批准的版本和 npm 包名公开发布，再从 Go Module Proxy 和 npm Registry 安装 `0.1.0` 并运行同样的用例。 |
| A14 HTTP JSON Poller | 从独立目录加载两个官方插件实例并连接本机 HTTP 服务。两个实例可分别保存相同的上游 ID 和内容，同一实例重复输入保持原行数，变更内容产生新版本。实例收到 `429` 时，控制 API 返回 `degraded` 并报告该实例的 `rate_limited`，另一个实例照常写入。请求超时仅影响对应实例，恢复后状态回到 `running`，重启后两个实例均无重复记录。 | 公开包已完成基础安装与配置校验，行为级公开包复验仍待继续。 |
| A15 PostgreSQL | 用真实 PostgreSQL 17 和专用只读账号测试五行、每页两行。注入第三行受理失败，重跑取得全部五行，后续重跑无重复。变更一行产生一个新版本，拒绝无 SELECT 权限的表。 | 公开包已完成基础安装与配置校验，行为级公开包复验仍待继续。 |
| A16 S3 兼容对象存储 | 用真实 RustFS 1.0.0 测试跨页列举、prefix 边界、中途写入失败后恢复、同对象新内容及无效凭据。仅允许列举和读取的 STS 凭据成功读取两条记录，写入测试被拒绝。用 macOS 安装包验证同一内容的两个显式对象版本均保留原始版本 ID。 | 公开包已完成基础安装与配置校验，行为级公开包复验仍待继续。 |
| A17 官方 Source 插件 | 候选包阶段已完成双平台官方插件版本、SHA-256、许可文件、配置和双形态验收。`v0.1.0` 公开 Release 复验完成，两个 Runtime 归档和 18 个 Source 归档的 SHA-256 均通过，macOS Runtime 离线运行得到三条记录，9 个 macOS Source 包配置校验通过。M1.1 的 RSS/Atom、IMAP、Discord 和 GitLab 插件属于后续增量。 | Linux CLI 和 Embedded 的 Telegram 真实联调暂缓。 |
| A18 官方插件持久确认 | 官方 Webhook 经 SQLite 写失败和 10,000 条队列上限验证 `503` 和 `Retry-After`，容量恢复后原请求可重试。在提交前、持久受理后且响应前分别断连。连接若还能发回响应，返回 `503` 和 `Retry-After`。重发同一 `Idempotency-Key` 后，SQLite 中只有一条记录。官方 JetStream 在真实 NATS 2.11.9 的相同受理窗口断连，broker 重投后仍有三个唯一 ID。现有 v1 第三方插件回归通过。 | 公开包已完成基础安装与配置校验，行为级公开包复验仍待继续。 |

## 公开 Release 复验记录

| 日期 | Release | 平台 | 结果 | 证据 |
| --- | --- | --- | --- | --- |
| 2026-12-01 | `v0.1.0` | macOS arm64 | Runtime 校验和、版本、配置校验和离线三条记录通过。9 个官方 Source 包配置校验通过 | GitHub Release 下载复验 |
| 2026-12-01 | `v0.1.0` | Linux x86_64 | Runtime 和 9 个官方 Source 包校验和通过 | GitHub Release 下载复验 |

## A10 试用记录

1. 每位开发者安装匹配本机系统的候选包。以打开包内 `QUICKSTART.md` 为起点，以在 SQLite 读到第一条记录为终点，记录耗时和是否求助。
2. Python 可用后，从打开外部 Source 模板开始计时。参与者修改模板的输出逻辑，在 SQLite 中读到对应结果时结束。记录耗时和卡点。
3. 从首次成功起跟踪七天，记录第二条 Pipeline、第二种来源或嵌入宿主中的一次真实复用。按[产品规格](../../planning/product-spec.md)报告达标人数，并保存与参与者原有方案的比较。

每位参与者留一行记录。计时从依赖就绪后开始，各项同时记录是否求助。首条数据和插件改写分别按 5 分钟、15 分钟统计独立完成人数，七天复用记录可复核的一次实际运行。 [产品规格](../../planning/product-spec.md)

| 匿名编号 | 候选版本与平台 | 首条数据耗时及是否求助 | 插件改写耗时及是否求助 | 七天内复用场景和日期 | 原有方案与主要卡点 |
| --- | --- | --- | --- | --- | --- |
|  |  |  |  |  |  |
