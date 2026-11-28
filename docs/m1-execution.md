# M1 实施与验收

首个对外版本应让开发者在 macOS 或 Linux 上运行、嵌入和扩展同一条管道。M1 从第一个可运行切片支持外部插件，交付含 Gmail 的五个真实来源，以及 Rust Embedded SDK、公开下载的 Go SDK 和公开 npm 安装的 Node.js SDK。目标版本为 `0.1.0` Developer Preview。发布日由验证结果决定。

## 开始实施前

| 责任 | 需确认的决定 | 验收证据 |
| --- | --- | --- |
| 产品负责人 | 首批用户、个人活动样例、包含 Gmail 的五个真实来源 | 以 [产品规格](product-spec.md) 和 [路线图](roadmap.md) 作为评审记录 |
| 技术维护者 | 持久受理后确认、共享 Runtime、首个切片的外部插件、Go 与 Node.js 本机客户端方案 | 通过 [运行时契约](runtime-spec.md) 与 [Monorepo 架构](architecture.md) 评审，记录批准日期与偏差 |
| 发布维护者 | 目标平台、MIT 发布范围、公开 Go Module 路径与 npm 包名 | 名称和针对指定平台的发布权限、依赖及包内容许可检查 |

本地离线开发需要 Rust/Cargo、Python 3、SQLite CLI 和 curl。SDK 构建和验收另外需要 Go、Node.js 和 npm。交付绑定的 Rust 工具链和所有 Rust 依赖在 M1-01 锁定，M1-06 锁定两种客户端 SDK 的最低支持版本并在 CI 验证。真实联调需要专用 Telegram Bot 和测试聊天、公开 GitHub 测试仓库、启用 JetStream 的 NATS 实例，以及启用 Gmail API 的 Google Cloud 项目、其 Desktop OAuth Client 与专用 Gmail 测试邮箱。GitHub 默认匿名读取，遇限流可使用最小权限测试凭据。Webhook 与 Gmail 联调使用合成内容。凭据从专用环境变量或权限受限的本地文件注入，产物仅保存脱敏输出。

Rust CLI、宿主示例、来源实现和两个 SDK 位于本工作区。真实服务测试通过各自的联调凭据运行。支持本机或专用测试端点上的 JetStream。

## 工单顺序

范围沿着可运行的纵向闭环扩展。每个工单的合并证据列在最后一栏，产品负责人和技术维护者可逐项签收。

| 工单 | 前置 | 实施范围与拟交付路径 | 合并条件 |
| --- | --- | --- | --- |
| **M1-01 双入口与插件闭环** | 产品与技术范围通过评审 | 创建 Cargo workspace、`crates/runtime`、`crates/cli`、共享组件注册入口与最小外部协议 Host。交付 `examples/offline/`、Rust 宿主示例和最小 Python Source/Sink | 两种入口处理相同的三个离线样本，输出 ID、来源和载荷一致。把最小插件复制到仓库外后，能完成外部 Source 到外部 Sink 的闭环。配置无效时在接入前退出 |
| **M1-02 持久交付** | M1-01 | 在 `crates/runtime/src/state/` 完成受理事务、容量控制、checkpoint、投递台账、重启和失败重试。补充主动中断测试点与 JSONL 尾部修复 | 事务前失败不推进 cursor。事务后、上游确认前中断可安全重放。单 Sink 报错时，另一 Sink 能正常提交。强停恢复后 SQLite 行数与预期一致 |
| **M1-03 Standalone 与控制 API** | M1-02 | 提供 `serve`、本机控制 API 和 SIGTERM 停止。补齐 Rust SDK 的状态与停止行为。完成 `deliveries retry` 本地运维入口 | 验证 loopback、鉴权、幂等启停与超时停止。第二个进程争用状态目录时返回冲突。切换宿主入口时恢复原有进度 |
| **M1-04 五个真实来源** | M1-02 | 在 `crates/runtime/src/sources/` 增加 Telegram、GitHub Issues、Gmail、Webhook 与 JetStream，每个组件配样例与测试。Gmail 样例包含本机 OAuth 授权与续期，联调文档和用例归入 `examples/live/`、`crates/cli/tests/` | 五个来源产生统一格式。完成 Telegram 确认、GitHub 分页与限流、Gmail 初始导入与增量恢复、Webhook 幂等冲突和 JetStream 重投验证 |
| **M1-05 插件兼容与故障处理** | M1-02 | 完善原生工厂 API、插件清单校验和外部 Host 恢复。定稿 `examples/plugins/python_source/`、`examples/plugins/python_sink/` 和 `protocol/` 插件契约样本。Python 示例使用标准库 | 外部开发者可在工作区外独立改写、运行。协议版本、帧大小、超时和进程退出处理通过。相同插件配置可由两种宿主加载 |
| **M1-06 Go 与 Node.js SDK** | M1-03 | 建立 `sdks/go/` 独立 Go module 和 `sdks/node/` 独立 npm package，交付带类型的启停与状态客户端、安装示例、版本元数据和共享控制 API 契约测试 | 两个 SDK 独立构建，对真实 API 通过启停、鉴权、超时与输出验证。候选分发产物可从项目外独立导入 |
| **M1-07 公开发布与试用** | M1-04、05、06 | 完成 Quickstart、平台支持、连接器边界、恢复说明和 MIT 许可。发布两平台二进制包、Go module 版本与公开 npm 版本 | 从公开平台在全新 Go 和 Node.js 项目按版本安装并连接真实 Runtime，完成完整验收矩阵和 3 位开发者试用 |

M1-01 到 M1-07 形成首期完整工作包。M1-01 已包含最小插件闭环，M1-05 负责对外兼容与故障验收。阶段内可先交付 M1a 样板和 M1b 试运行，再签收 M1c 首发范围。

## CLI 与示例验收

拟公开命令包括 `validate CONFIG`、`run CONFIG [--once]`、`serve CONFIG [--no-start]` 和 `deliveries retry DELIVERY_ID`。后三个命令通过 `--state-dir DIR` 指定本机状态。常驻控制接口用 `--listen IP:PORT`，缺省为 `127.0.0.1:7788`，读取 `BOWERO_CONTROL_TOKEN`。传入 `--no-start` 时由 SDK 启动已加载的 Pipeline。`run --once` 仅接受有限来源，消费结束后需等待全部成功或明确失败。正常完成返回 0，配置错误返回 2，执行失败或有未解决交付返回 1。无效配置在建立上游连接前退出。

在项目根目录执行以下命令。本地样例和前两条 `run` 调用均在 M1-01 落地。重跑时换临时目录。

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

demo_dir="$(mktemp -d)"
mkdir -p "$demo_dir/standalone" "$demo_dir/embedded"
cp examples/offline/pipeline.yaml examples/offline/input.jsonl "$demo_dir/standalone/"
cp examples/offline/pipeline.yaml examples/offline/input.jsonl "$demo_dir/embedded/"

cargo run -p bowero -- validate "$demo_dir/standalone/pipeline.yaml"
cargo run -p bowero -- run "$demo_dir/standalone/pipeline.yaml" --once --state-dir "$demo_dir/standalone/state"
cargo run -p bowero-runtime --example embedded -- "$demo_dir/embedded/pipeline.yaml" --once --state-dir "$demo_dir/embedded/state"

test "$(wc -l < "$demo_dir/standalone/output/activity.jsonl")" -eq 3
test "$(wc -l < "$demo_dir/embedded/output/activity.jsonl")" -eq 3
test "$(sqlite3 "$demo_dir/standalone/output/activity.db" 'SELECT count(*) FROM records;')" -eq 3
test "$(sqlite3 "$demo_dir/embedded/output/activity.db" 'SELECT count(*) FROM records;')" -eq 3

sqlite3 "$demo_dir/standalone/output/activity.db" "SELECT id, json_extract(record_json, '$.source'), json_extract(record_json, '$.payload') FROM records ORDER BY id;" > "$demo_dir/standalone.records"
sqlite3 "$demo_dir/embedded/output/activity.db" "SELECT id, json_extract(record_json, '$.source'), json_extract(record_json, '$.payload') FROM records ORDER BY id;" > "$demo_dir/embedded.records"
diff -u "$demo_dir/standalone.records" "$demo_dir/embedded.records"
```

预期是两个数据库各有 3 条，两个 JSONL 文件各有 3 个完整且可解析的记录，`diff` 无差异。复用原 Standalone 状态目录再次运行，应保持 3 条 SQLite 记录和 3 行 JSONL，因为这些投递均已确认。独立新运行生成的采集时间允许不同。

## 发布验证矩阵

`crates/cli/tests/acceptance.rs` 负责双入口、状态接口、真实磁盘和故障注入。标记为忽略的真实联调存放在 `crates/cli/tests/live_connectors.rs`，标准 CI 默认运行确定性测试。首次发布由维护者单独执行真实联调。

| ID | 操作 | 通过标准和保存的证据 |
| --- | --- | --- |
| A01 | 无网络执行离线样例和第二次启动 | 两种入口同输出，重跑时已确认投递保持记录数。保存 CLI 退出码、计数与比较结果 |
| A02 | 在受理事务前以及事务提交后、上游确认前分别终止子进程 | 前者可通过上游重放恢复且记录被受理一次。后者重启后继续投递，上游重放被去重。保存游标或 broker ACK 与持久记录数 |
| A03 | 一个 Sink 失败直到 `needs_attention`，另一个继续写。修复后恢复失败投递。另测写成功后、更新投递台账前中断 | 只补未确认目的地。SQLite 主键保持唯一，JSONL 可见同 ID 的重放行。保存两个 Sink 的独立状态、重试次数与最终记录数 |
| A04 | 用小容量让队列填满，并模拟状态库权限错误或磁盘写失败 | 上游确认未推进，Webhook 返回 `503`，可用容量恢复后继续接收。保存错误码、积压量和重新提交后的检查点 |
| A05 | 改坏 YAML、声明未知插件、移除凭据、争用状态目录，或修改带积压管道的 Sink 路径 | 读取上游前失败并指出字段或锁。凭据、消息正文和完整请求 URL 未进入日志或状态输出。保存脱敏样例 |
| A06 | 对真实 Telegram Bot 发专用测试消息。轮询真实 GitHub 仓库。向本机 Webhook 发送额外的记录与重复记录 | Telegram 收到标记消息并按持久状态确认。GitHub 返回目标 Issue 且不含 PR。Webhook 未授权、同键同内容及同键异内容分别符合契约。保存记录来源、状态与测试标记 |
| A07 | 向真实 JetStream 发布 3 条消息，模拟一个消息的 ACK 丢失并恢复进程 | broker 至少重投一次，SQLite 最终有 3 条唯一记录。保存 durable consumer 状态和输出摘要 |
| A08 | 在工作区外创建 Source 和 Sink，用 CLI 和 Rust Embedded 分别运行。再让插件版本不兼容、超时、退出或发非法帧 | 正常时经公共协议完成持久受理与输出。异常时核心继续运行、相关组件报错、未确认交付可恢复 |
| A09 | 在两个发布平台从下载包运行 Quickstart 和退出恢复 | CPU 架构和目标系统匹配，保存 CI 运行记录、版本、包哈希和安装验证结果 |
| A10 | 完成 3 位用户的计时与 7 天复用观察 | 按产品指标记录每人耗时、是否求助、是否复用以及主要阻塞。保存匿名试用记录 |
| A11 | Go、Node.js 分别连接真实的 `serve --no-start`，启动同一个离线示例。外部 Source 向外部 Sink 和 SQLite 交付。SDK 查询状态并停止，再测重复启停、错误令牌和客户端取消 | 两次独立运行的目的地各收到三条预期记录。两个 SDK 均可停止和再次启动，重复调用遵守 API 契约。失败以类型化错误返回。保存两种语言集成结果、包内容与独立导入证据 |
| A12 | 使用真实 Gmail 测试邮箱。授权后导入已有标记邮件，停机时投递一封新标记邮件，再从 checkpoint 启动并重跑。用确定性用例覆盖 access token 刷新、失效游标和授权撤销 | 初始与增量邮件分别到达配置目的地。同邮件 ID 的 SQLite 记录保持唯一。access token 可刷新，游标 404 触发配置窗口内重同步，授权撤销时报需重新授权。保存脱敏记录与恢复证据 |
| A13 | 在仓库外全新 Go 和 Node.js 项目分别从公开 Go Module Proxy 和 npm Registry 安装 `0.1.0`，导入各自 SDK 并运行独立示例 | 无仓库本地路径或私有拉取凭据即可安装指定版本。两个实际安装的 SDK 均能调用同版本 Runtime，保存版本、公开包链接、输出和发布提交 |

```bash
cargo test -p bowero --test acceptance
cargo test -p bowero --test live_connectors telegram_bot -- --ignored --exact --nocapture
cargo test -p bowero --test live_connectors github_issues -- --ignored --exact
cargo test -p bowero --test live_connectors gmail -- --ignored --exact --nocapture
cargo test -p bowero --test live_connectors jetstream_redelivery -- --ignored --exact
```

M1-06 落地后，在项目根目录运行双 SDK 实机验收。集成测试使用 `BOWERO_BIN` 启动各自的 Standalone 实例，为每个用例生成测试令牌、临时状态目录和监听端口。

```bash
cargo build --locked -p bowero
export BOWERO_BIN="$(pwd)/target/debug/bowero"
(cd sdks/go && go test ./...)
(cd sdks/node && npm test && npm pack --dry-run)
```

真实联调从 `BOWERO_TELEGRAM_BOT_TOKEN`、`BOWERO_GITHUB_REPOSITORY`（`owner/repo`）和 `BOWERO_NATS_URL` 读取输入。可选 `BOWERO_GITHUB_TOKEN` 供限流或仓库访问使用。Gmail 读 `BOWERO_GMAIL_ACCOUNT` 和 `BOWERO_GMAIL_CREDENTIALS_FILE`，通过真实来源示例中的授权说明配置。Telegram 操作者将用例打印的标记发送给专用 Bot。Gmail 操作者在终端按提示发送两封标记邮件，分别在首次启动前和停机期间确认邮件出现在测试 Inbox。JetStream 用例在专用测试实例创建独立 stream、subject 和 consumer，发布 3 条并清理测试资源。Webhook 检查归入 `acceptance`，由测试进程在临时端口启动。保存验收时间、版本或提交、平台、用例 ID、预期、实际与证据路径。 [真实来源配置](../examples/live/README.md)

## SDK 公开发布与安装验收

Runtime 构建后，`scripts/package-runtime.sh` 将可执行文件、[Quickstart](../QUICKSTART.md)、离线样例和外部插件模板装入发行包。脚本也生成目标平台的 `THIRD_PARTY`，包含 Cargo 锁定依赖的许可证索引和随依赖分发的声明文件。发布维护者在解包后核对许可证，并从发行包直接运行两个样例。

1. 发布维护者确认公开 GitHub 仓库可用、Go module path 对应 `sdks/go/go.mod`，并确认 npm 包名、账号权限和发布认证。选定通过发布前矩阵的同一提交，确认 Runtime、Go SDK 与 Node.js SDK 对应 `0.1.0`，SDK 示例使用该版本的 Runtime。 [Go 模块发布](https://go.dev/doc/modules/publishing) · [npm 公开发布规则](https://docs.npmjs.com/creating-and-publishing-scoped-public-packages/)
2. 对该提交推送 Go 子模块标签 `sdks/go/v0.1.0`。在同一提交的 `sdks/node/` 目录执行 `npm publish --access public --registry=https://registry.npmjs.org`。从仓库外确认公开安装。已发布版本发生问题时，修复后发布新的 patch 版本。 [Go 版本标签规则](https://go.dev/ref/mod#vcs-version) · [npm 公开发布规则](https://docs.npmjs.com/creating-and-publishing-scoped-public-packages/)
3. 从干净环境执行公开安装验收。脚本为两套 SDK 分别创建新项目，禁用本地 Go workspace 与 npm 账号配置，从公开平台安装指定版本，然后使用该 SDK 驱动匹配版本的 Runtime，并核对两个目的地的输出。把 Go module、pkg.go.dev 文档页、npm 包页与验收结果写入发布说明。`BOWERO_NPM_PACKAGE` 为已批准并发布的实际包名。

```bash
python3 scripts/verify-public-sdks.py "${BOWERO_NPM_PACKAGE:?}" \
  --runtime ./target/release/bowero --version 0.1.0
```

## 中断、回退与后续投入

疑似丢失或目的地损坏时先停止 Source，保留状态目录及各目的地快照，避免重复覆盖。修复目的地后，在运行时停止的情况下用同版 CLI 按 `delivery_id` 标记重试，再用同配置启动并核对待处理计数。CLI 拒绝重试已交付记录。管理者可以在排空后切换配置。凡更新状态 Schema 的版本必须通过升级样本测试，处置回退时从已确认兼容的状态备份恢复或继续使用能读当前格式的版本。单独换回旧二进制之前要确认状态兼容。涉及已接收新增数据时，先核对上游重放窗口和输出状态。

发布前完成 A01–A12。其中 A10 的采样结果用于决定优先修复入门流程或启动 M2。SDK 公布版本后执行 A13，两个 SDK 都通过公开安装与运行验收后才签收 M1。依赖条件未就绪时可以签收 M1a 或 M1b 的内部交付，并记录缺失的正式验收项。

[文档索引](../README.md) · [运行时规格](runtime-spec.md) · [阶段路线图](roadmap.md)
