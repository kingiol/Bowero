# M1 实施与验收

M1 让开发者在 macOS 或 Linux 上运行、嵌入和扩展同一条管道。M1 覆盖九个来源类别，每类一个代表 Source，九种 Source 均可通过官方插件独立安装。M1 同时交付 Rust Embedded SDK 和可按版本安装的 Go 与 Node.js SDK 候选包。目标版本为 `0.1.0` Developer Preview，公开发布另行安排。 [来源清单与部署契约](runtime-spec.md#来源与目的地)

## M1 签收条件

完成 A01–A09、A11–A12 与 A14–A18 的候选验收。A09 使用两平台候选归档验收安装和运行。A17 的 Telegram 真实联调用 macOS 的 CLI 和 Rust Embedded 验收。Go 与 Node.js SDK 均需在仓库外安装候选版本，并驱动同版 Runtime 完成 A11。

Linux Telegram 真实联调、公开发布、公开安装复验（包括 A13）和开发者试用（A10）列为后续事项。公开分发仍按发布流程验证版本、归档校验和及安装结果。试用结果用于指导入门改进和后续产品投入。 [候选验收证据](m1-verification.md)

## 开始实施前

| 责任 | 需确认的决定 | 验收证据 |
| --- | --- | --- |
| 产品负责人 | 首批用户、个人活动样例、九类代表 Source 和官方插件化 | 以 [产品规格](product-spec.md) 和 [路线图](roadmap.md) 作为评审记录 |
| 技术维护者 | 持久受理后确认、共享 Runtime、官方插件形态与向后兼容、Go 与 Node.js 本机客户端方案 | 通过 [运行时契约](runtime-spec.md) 与 [Monorepo 架构](architecture.md) 评审，记录批准日期与偏差 |
| 发布维护者 | 目标平台、MIT 发布范围、公开 Go Module 路径与 npm 包名 | 名称和针对指定平台的发布权限、依赖及包内容许可检查 |

本地离线开发需要 Rust/Cargo、Python 3、SQLite CLI 和 curl。SDK 构建和验收另外需要 Go、Node.js 和 npm。交付绑定的 Rust 工具链和所有 Rust 依赖在 M1-01 锁定，M1-06 锁定两种客户端 SDK 的最低支持版本并在 CI 验证。真实联调需要专用 Telegram Bot 和测试聊天、公开 GitHub 测试仓库、启用 JetStream 的 NATS 实例，以及启用 Gmail API 的 Google Cloud 项目、其 Desktop OAuth Client 与专用 Gmail 测试邮箱。GitHub 默认匿名读取，遇限流可使用最小权限测试凭据。Webhook 与 Gmail 联调使用合成内容。凭据从专用环境变量或权限受限的本地文件注入，产物仅保存脱敏输出。

Rust CLI、宿主示例、来源实现和两个 SDK 位于本工作区。真实服务测试通过各自的联调凭据运行。支持本机或专用测试端点上的 JetStream。

新增来源验收使用可控制响应的本机 HTTP 测试服务、真实的 PostgreSQL 测试库和真实的 S3 兼容测试服务。PostgreSQL 使用专用只读账号与合成数据。对象存储使用测试 bucket，插件凭据只需列举和读取权限。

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
| **M1-08 官方插件基础与 JSONL** | M1-01、M1-05 | 共用 `local_jsonl` 采集逻辑与 Source Type，提供首个官方插件可执行文件、清单和仓库外运行示例。内置和插件配置同用已声明的输入路径、ID 与 cursor 规则 | 两种形态在独立启动时输出等价，双向切换既有状态后无重复。保留输入输出路径冲突保护 |
| **M1-09 HTTP JSON Poller** | M1-08 | 交付官方 Source 插件、HTTP 轮询样例和错误恢复用例 | A14 通过 |
| **M1-10 PostgreSQL 快照** | M1-08 | 交付官方 Source 插件、只读连接配置及快照样例 | A15 通过 |
| **M1-11 S3 兼容对象存储** | M1-08 | 交付官方 Source 插件、按 prefix 读取 JSONL 的配置和样例 | A16 通过 |
| **M1-12 内置 Source 插件化** | M1-04、M1-08 | 为 Telegram、GitHub Issues、Gmail、HTTP Webhook 和 JetStream 提供官方插件形态。Webhook 和 JetStream 接入逐条持久受理结果 | 五个新增插件包保持各自原有行为，A17 的双形态验证与 A18 的故障验证通过 |
| **M1-07 候选打包与交付** | M1-04 至 M1-06、M1-08 至 M1-12 | 完成 Quickstart、平台支持、连接器边界、恢复说明和 MIT 许可。制作两平台 Runtime、九种官方 Source 插件及 Go 和 Node.js SDK 候选包 | 从候选归档运行 Runtime 和官方插件。仓库外按候选版本安装两个 SDK 并连接实际 Runtime，保存结果和归档 SHA-256 |

M1a 样板和 M1b 试运行可独立签收。首发按依赖推进。先完成 M1-08，M1-09 至 M1-12 可并行，全部完成后执行 M1-07。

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

### 在独立 Rust 应用中嵌入

用 `cargo package --locked -p bowero-runtime` 生成 `bowero-runtime-0.1.0.crate`。解包到独立应用根目录，在应用的 `Cargo.toml` 中加入以下依赖，并将离线样例的 `pipeline.yaml` 和 `input.jsonl` 复制到应用根目录。

```toml
[dependencies]
bowero-runtime = { path = "./bowero-runtime-0.1.0" }
tokio = { version = "1", features = ["macros", "rt-multi-thread", "signal"] }
```

将以下内容保存为 `src/main.rs`。运行 `cargo run` 后，用另一个终端查询 `output/activity.db`，预期有三条记录。按 Ctrl+C 等待 Runtime 停止，再复用同一 `.state` 重启，记录数仍为三。

```rust
use bowero_runtime::{LoadedPipeline, Registry, Runtime};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pipeline = LoadedPipeline::load("pipeline.yaml", Registry::default())?;
    let runtime = Runtime::open(pipeline, ".state")?;
    runtime.start(false).await?;
    tokio::select! {
        result = runtime.wait() => result?,
        signal = tokio::signal::ctrl_c() => {
            signal?;
            runtime.shutdown().await?;
        }
    }
    Ok(())
}
```

### 在 macOS 上断点调试

用 Debug 构建和一份全新的离线样例启动 LLDB。已有状态可能已经处理完样例，换一份临时目录可以稳定触发第一条记录的受理。

```bash
cargo build --locked -p bowero
debug_dir="$(mktemp -d)"
cp examples/offline/{pipeline.yaml,input.jsonl} "$debug_dir/"
lldb -- target/debug/bowero run "$debug_dir/pipeline.yaml" --once --state-dir "$debug_dir/state"
```

在 LLDB 中对 `State::accept` 内的第一条语句设置断点。本地版本可用 `breakpoint set --file state.rs --line 244`，随后执行 `run` 和 `bt 5`。命中后可看到 `SourceContext::try_accept` 调用 SQLite 受理事务。输入与 checkpoint 的持久化放在同一事务中。用 `breakpoint disable 1` 后 `continue` 让样例运行结束，再用 `sqlite3 "$debug_dir/output/activity.db" 'SELECT count(*) FROM records;'` 核对结果。 [受理事务代码](../crates/runtime/src/state.rs)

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
| A09 | 在两个目标平台从候选归档运行 Quickstart 和退出恢复 | CPU 架构和目标系统匹配，保存版本、包哈希、安装结果和已有 CI 运行记录 |
| A10 | 后续邀请 3 位用户进行计时与 7 天复用观察 | 按产品指标记录每人耗时、是否求助、是否复用以及主要阻塞。保存匿名试用记录 |
| A11 | Go、Node.js 分别连接真实的 `serve --no-start`，启动同一个离线示例。外部 Source 向外部 Sink 和 SQLite 交付。SDK 查询状态并停止，再测重复启停、错误令牌和客户端取消 | 两次独立运行的目的地各收到三条预期记录。两个 SDK 均可停止和再次启动，重复调用遵守 API 契约。失败以类型化错误返回。保存两种语言集成结果、包内容与独立导入证据 |
| A12 | 使用真实 Gmail 测试邮箱。授权后导入已有标记邮件，停机时投递一封新标记邮件，再从 checkpoint 启动并重跑。用确定性用例覆盖 access token 刷新、失效游标和授权撤销 | 初始与增量邮件分别到达配置目的地。同邮件 ID 的 SQLite 记录保持唯一。access token 可刷新，游标 404 触发配置窗口内重同步，授权撤销时报需重新授权。保存脱敏记录与恢复证据 |
| A13 | 公开发布后，在仓库外全新 Go 和 Node.js 项目分别从公开 Go Module Proxy 和 npm Registry 安装 `0.1.0`，导入各自 SDK 并运行独立示例 | 无仓库本地路径或私有拉取凭据即可安装指定版本。两个实际安装的 SDK 均能调用同版本 Runtime，保存版本、公开包链接、输出和发布提交 |
| A14 | 通过官方 HTTP JSON Poller 插件访问本机测试 HTTP API，依次返回重复数据、同 ID 新版本、`429` 与超时，再恢复响应并重启 Runtime | 同内容重发不增加记录，同 ID 的变更产生一条新版本，限流和超时期间不误报成功，恢复后新记录正常入库。保存请求时序和 SQLite 记录 ID |
| A15 | 通过官方 PostgreSQL 插件和只读账号读取超过一页的测试表。中途停机，随后重新读取，并验证权限错误 | 行按稳定版本标识去重，重启后完整覆盖测试数据，权限不足时报脱敏错误。保存测试角色权限、分页边界和 SQLite 记录 ID |
| A16 | 通过官方 S3 兼容插件读取跨页列举的 JSONL 对象，在对象处理中断后重跑。加入前缀外对象与对象新版本，并测试拒绝访问 | 只采集配置 prefix 内的对象，已受理的行无重复，同对象新版本可读，权限不足时报脱敏错误。保存对象版本与 SQLite 记录 ID |
| A17 | 在 macOS arm64 和 Linux x86_64 的干净环境中，用预构建的 CLI 和 Rust Embedded 示例宿主加载单独解包的九种官方插件。对六种内置 Source 比较同输入结果，并轮流复用同一状态目录切换内置和插件模式 | 无需重新编译宿主即可加载包。九种都能按清单运行。六种双形态的记录 ID、来源、载荷和已有 cursor 语义一致，排空后切换无需重新导入，存在积压时拒绝不兼容的切换。保存包哈希、兼容版本及两种形态的输出和状态证据 |
| A18 | 在 Webhook 与 JetStream 插件的持久受理前和提交后、上游确认前分别注入进程中断。复测容量耗尽、同键冲突、broker 重投以及既有 v1 Python 插件 | 受理失败不产生成功响应或 ACK。提交后丢失确认时可重放，SQLite 中同 ID 唯一。Webhook 保留 `409`、`503` 和 `Retry-After`，JetStream 重投最终可确认。既有 v1 插件在新 Runtime 正常运行 |

```bash
cargo test -p bowero --test acceptance
cargo test -p bowero --test live_connectors telegram_bot -- --ignored --exact --nocapture
cargo test -p bowero --test live_connectors github_issues -- --ignored --exact
cargo test -p bowero --test live_connectors gmail -- --ignored --exact --nocapture
cargo test -p bowero --test live_connectors jetstream_redelivery -- --ignored --exact
cargo test --locked -p bowero --test official_sources -- --nocapture
cargo test --locked -p bowero --test acceptance official_webhook_replays_when_the_commit_reply_is_lost -- --exact
cargo test --locked -p bowero --test live_connectors official_jetstream_redelivery -- --ignored --exact
```

M1-06 落地后，在项目根目录运行双 SDK 实机验收。集成测试使用 `BOWERO_BIN` 启动各自的 Standalone 实例，为每个用例生成测试令牌、临时状态目录和监听端口。

```bash
cargo build --locked -p bowero
export BOWERO_BIN="$(pwd)/target/debug/bowero"
(cd sdks/go && go test ./...)
(cd sdks/node && npm test && npm pack --dry-run)
```

真实联调从 `BOWERO_TELEGRAM_BOT_TOKEN`、`BOWERO_GITHUB_REPOSITORY`（`owner/repo`）和 `BOWERO_NATS_URL` 读取输入。可选 `BOWERO_GITHUB_TOKEN` 供限流或仓库访问使用。Gmail 读 `BOWERO_GMAIL_ACCOUNT` 和 `BOWERO_GMAIL_CREDENTIALS_FILE`，通过真实来源示例中的授权说明配置。Telegram 操作者将用例打印的标记发送给专用 Bot。Gmail 操作者在终端按提示发送两封标记邮件，分别在首次启动前和停机期间确认邮件出现在测试 Inbox。JetStream 用例在专用测试实例创建独立 stream、subject 和 consumer，发布 3 条并清理测试资源。Webhook 检查归入 `acceptance`，由测试进程在临时端口启动。保存验收时间、版本或提交、平台、用例 ID、预期、实际与证据路径。 [真实来源配置](../examples/live/README.md)

`official_github_issues` 用一个稳定且含 Issue 的公开仓库，比较独立的内置和插件扫描，再复用内置状态在两种形态间切换。`official_jetstream_redelivery` 在重投验证后复用同一消费者切换两次，继续发布消息，并用独立消费者重放同一批消息对照输出。`official_telegram_bot` 每次切换后提示发送下一条标记消息，核对 offset 和已保存消息。`official_gmail` 在内置形态完成首次同步，停机收件后用插件继续增量，再切回内置，并与一次独立插件扫描比较标记邮件。

```bash
cargo build --locked --release -p bowero --bins
cargo build --locked --release -p bowero-runtime --example embedded
bash scripts/package-runtime.sh
bash scripts/package-source-plugins.sh
bash scripts/verify-source-packages.sh dist/bowero-0.1.0-macos-arm64.tar.gz \
  target/release/examples/embedded
```

Linux 上将包名后缀换成 `linux-x86_64`。Linux 发布构建和安装验收使用 Ubuntu 22.04 x86_64，glibc 基线为 2.35。验证脚本检查十个归档的 SHA-256、九个插件的二进制版本及示例配置，并让 CLI 和 Embedded 分别运行独立解包的 JSONL 插件，再复用状态运行。真实服务联调使用各包的 `pipeline.yaml`，按包内说明配置测试端点。PostgreSQL 样例可用 `page_size: 2` 读取至少五条合成记录，再沿用 `--state-dir` 重跑。S3 测试 bucket 至少配置两个跨列举页的 JSONL 对象，并设置一个不应被读取的相邻 prefix。更改一个对象后重跑，核对 SQLite 中的记录 ID 和版本。 [PostgreSQL 插件样例](../examples/official/postgres_snapshot/README.md) · [S3 插件样例](../examples/official/s3_jsonl/README.md)

用 `live_connectors` 验收解包后的 GitHub Issues、JetStream、Gmail 和 Telegram 时，把 Runtime 和对应的官方 Source 解到同一个目录，保留归档内的目录名。`BOWERO_LIVE_CANDIDATE` 指向该目录的绝对路径。再设置 `BOWERO_LIVE_EMBEDDED` 为预构建示例宿主的绝对路径，可以在 Embedded 下执行同一用例。

## 公开发布与安装验收

公开发布说明以 [0.1.0 Developer Preview 草案](releases/0.1.0.md) 为起点。发布验收后将公开下载地址、SDK 包页和实际安装结果补入说明。

Runtime 构建后，`scripts/package-runtime.sh` 将可执行文件、[Quickstart](../QUICKSTART.md)、离线样例和外部插件模板装入发行包。脚本也生成目标平台的 `THIRD_PARTY`，包含 Cargo 锁定依赖的许可证索引和随依赖分发的声明文件。发布维护者在解包后核对许可证，并从发行包直接运行两个样例。

发布前用 `--candidate-ref` 在临时 Git 仓库生成 Go 子模块标签和 npm tarball，再从仓库外的项目安装精确版本。Runtime 参数指向由该提交构建并解包的二进制。GitHub CI 会对两个目标平台运行这个检查，并将 Linux 任务中已验证的 npm tarball 和 SHA-256 放入对应构建产物。候选验收通过后，用同一脚本的默认模式验证公开 Registry。

```bash
python3 scripts/verify-public-sdks.py @bowero/sdk \
  --runtime /path/to/unpacked/bowero --version 0.1.0 --candidate-ref HEAD \
  --npm-dist-dir dist
```

1. 发布维护者确认公开 GitHub 仓库可用、Go module path 对应 `sdks/go/go.mod`，并确认 npm 包名、账号权限和发布认证。选定通过发布前矩阵的同一提交，确认 Runtime、官方 Source 插件、Go SDK 与 Node.js SDK 的兼容版本。SDK 示例使用 `0.1.0` Runtime。 [Go 模块发布](https://go.dev/doc/modules/publishing) · [npm 公开发布规则](https://docs.npmjs.com/creating-and-publishing-scoped-public-packages/)
2. 对该提交推送 Go 子模块标签 `sdks/go/v0.1.0`。从同一提交的 CI 产物取 `bowero-sdk-0.1.0.tgz`，用 `shasum -a 256 -c bowero-sdk-0.1.0.tgz.sha256` 核对后执行 `npm publish ./bowero-sdk-0.1.0.tgz --access public --registry=https://registry.npmjs.org`。已发布版本发生问题时，修复后发布新的 patch 版本。 [Go 版本标签规则](https://go.dev/ref/mod#vcs-version) · [npm publish](https://docs.npmjs.com/cli/v11/commands/npm-publish/)
3. 将 Runtime 和九种官方 Source 的匹配平台安装包发布到 GitHub Release。每种插件附清单、示例配置、兼容版本、许可证和 SHA-256。维护者从公开下载地址复验 A09 和 A17 的安装部分，核对候选包与下载包的哈希。
4. 从干净环境执行 SDK 公开安装验收。脚本为两套 SDK 分别创建新项目，禁用本地 Go workspace 与 npm 账号配置，从公开平台安装指定版本，然后使用该 SDK 驱动匹配版本的 Runtime，并核对两个目的地的输出。把 Go module、pkg.go.dev 文档页、npm 包页、官方插件下载链接与验收结果写入发布说明。`BOWERO_NPM_PACKAGE` 为已批准并发布的实际包名。

```bash
python3 scripts/verify-public-sdks.py "${BOWERO_NPM_PACKAGE:?}" \
  --runtime ./target/release/bowero --version 0.1.0
```

## 中断、回退与后续投入

疑似丢失或目的地损坏时先停止 Source，保留状态目录及各目的地快照，避免重复覆盖。修复目的地后，在运行时停止的情况下用同版 CLI 按 `delivery_id` 标记重试，再用同配置启动并核对待处理计数。CLI 拒绝重试已交付记录。管理者可以在排空后切换配置。凡更新状态 Schema 的版本必须通过升级样本测试，处置回退时从已确认兼容的状态备份恢复或继续使用能读当前格式的版本。单独换回旧二进制之前要确认状态兼容。涉及已接收新增数据时，先核对上游重放窗口和输出状态。

M1 按[候选验收条件](#m1-签收条件)签收。对外发布后执行 A13，并从公开下载地址复验 Runtime 和九种官方 Source 的安装。邀请开发者试用时按 A10 的步骤记录结果。

[文档索引](../README.md) · [运行时规格](runtime-spec.md) · [阶段路线图](roadmap.md)
