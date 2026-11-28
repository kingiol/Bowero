# M1 实施与验收记录

当前候选版为 `0.1.0`。记录区分本机实测、模拟上游和待执行的外部验收。完整通过条件见 [M1 实施与验收](m1-execution.md)。

| 验收 | 当前证据 | 后续证据 |
| --- | --- | --- |
| A01 双入口与重跑 | macOS 上实际运行 CLI 和 Rust Embedded，各产生三条 JSONL 和 SQLite 记录。记录 ID、来源和载荷一致。相同状态重跑不增加行数。Linux x86_64 断网容器中重新运行发行包与 Embedded 示例，记录仍一致，重跑后每个目的地仍是三条。 |  |
| A02 受理事务边界 | 子进程在受理前、提交后分别被终止。重开 SQLite 检查 checkpoint 和待投递记录。事务故障以 SQLite 触发器验证回滚。 | 实际 Gmail 与 Telegram 的来源侧恢复另见 A06、A12。 |
| A03 目的地恢复 | JSONL 损坏触发独立失败，SQLite 正常提交。修复与重试只补 JSONL。模拟写入成功未记录台账时，JSONL 可重复同 ID。真实外部 Sink 在写入后、返回 ACK 前被强停，重启得到三条唯一结果。 |  |
| A04 容量保护 | 小容量状态库与 Webhook 同时验证回压、`503` / `Retry-After`、重复请求确认和容量恢复。持久化失败测试验证 checkpoint 不推进。 |  |
| A05 配置与状态锁 | 真实 CLI 验证输出路径冲突、缺少凭据、状态目录争用和带积压时变更目的地。另覆盖 Pipeline 文件相同但输出软链接改指、插件清单变更，以及输入输出共用硬链接。用旧 Linux 候选生成积压后，新候选保留账本并恢复投递。插件与 SDK 错误使用脱敏码。 |  |
| A06 Telegram、GitHub、Webhook | 已从真实 GitHub 公共仓库读取 Issue，测试出口匿名配额受限，使用本机已授权 GitHub CLI 凭据复测通过。分页模拟确认限流后继续重试同一页并过滤 PR。真实本机 Webhook 覆盖 401、400、202 和 409。Telegram 的 offset 边界由模拟 Bot API 验证。 | 使用专用 Telegram Bot 和测试消息完成真实联调。 |
| A07 JetStream | 本机真实 NATS Server 2.11.9。测试先取一条且不 ACK，再启动 Runtime，确认 broker 重投，最终输出三个唯一 ID。 |  |
| A08 插件 | 仓库外 Python Source 与 Sink 在 CLI 和 Embedded 均运行，切换宿主并复用状态目录后保持三条输出。覆盖版本不兼容、非法 JSON-RPC、握手超时和异常进程恢复。独立 Rust 项目从 `bowero-runtime` 源码包接入原生 Source、Processor 和 Sink，核验两个 Source 实例独立、转换和过滤结果一致、重启后两处目的地均无重复。源码包包含项目许可证。 |  |
| A09 平台发布包 | macOS arm64 和 Linux x86_64 归档通过 SHA-256 校验。两平台从新解包目录运行 Quickstart，离线重跑仍为三条记录，修改过的包内插件向两个目的地各写入三条转换后的记录。Linux 在 Debian 12 x86_64 断网容器验证。既有可执行文件重新打包后字节一致，两份归档各包含 212 项 Cargo 依赖的许可证和声明索引。两平台各有 22 项测试通过，双平台 workflow 通过 actionlint。 | 公开候选版本的 GitHub 托管 CI 运行记录与发布下载验收。 |
| A10 开发者试用 | 两平台发行包均包含 Quickstart 和可改写的外部插件模板，已独立解包复验。 | 记录三位开发者的首条数据、插件接入和七天复用结果。 |
| A11 双 SDK | Go 和 Node.js 各自驱动真实 Standalone 与外部插件。覆盖重复启停、鉴权、取消、两个目的地中的三条记录和 SQLite 核对。另在 Go 1.23.12 与 Node.js 22 验证。 |  |
| A12 Gmail | 本地模拟 Google OAuth 和 Gmail API，覆盖令牌刷新、首次导入、停机收件后从原游标恢复增量、失效游标重新扫描并去重，以及授权撤销。交互式真实联调用例只有在操作者确认第二封邮件已进入 Inbox 后才重启 Runtime，并检查 checkpoint 推进和再次重启后的记录唯一性。 | 用专用 Gmail Inbox、真实 OAuth 与测试邮件执行交互式用例。 |
| A13 公开安装 | 仓库外 Go 项目按 `v0.1.0` 从隔离的本地 Git 仓库解析 `sdks/go/v0.1.0`，下载的 module ZIP 包含项目许可证。独立 Node.js 项目安装 npm 候选 tarball，公开类型声明通过 TypeScript strict 编译。两套按版本安装的候选包均驱动 Runtime 向两个目的地各写入三条记录。公开安装脚本位于 `scripts/verify-public-sdks.py`。 | 按批准的版本和 npm 包名公开发布，再从 Go Module Proxy 和 npm Registry 安装并运行同样的用例。 |

## A10 试用记录

1. 每位开发者安装匹配本机系统的候选包。以打开包内 `QUICKSTART.md` 为起点，以在 SQLite 读到第一条记录为终点，记录耗时和是否求助。
2. Python 可用后，从打开外部 Source 模板开始计时。参与者修改模板的输出逻辑，在 SQLite 中读到对应结果时结束。记录耗时和卡点。
3. 从首次成功起跟踪七天，记录第二条 Pipeline、第二种来源或嵌入宿主中的一次真实复用。按[产品规格](product-spec.md)报告达标人数，并保存与参与者原有方案的比较。

试用记录使用匿名编号、候选版本、环境、三项结果与主要卡点。真实联调和试用记录保留脱敏后的复验信息。
