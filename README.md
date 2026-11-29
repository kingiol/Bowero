# Bowero

Bowero 是面向本地优先应用、桌面应用和 Agent 应用开发者的可嵌入数据运行时。开发者用同一份 Pipeline 配置采集本地与外部数据，统一为带来源标识的记录，再交付到自己选择的文件、数据库或自定义目的地。Embedded 把运行时放进宿主应用，Standalone 把同一个运行时作为独立进程运行。

已有 `0.1.0` 开发候选包可供试用。Hybrid 指运行架构，项目采用 MIT 许可证。首发范围和当前验收证据见 [M1 验收记录](docs/m1-verification.md)。

M1 Developer Data Runtime 交付九类来源和九种可独立安装的官方 Source 插件。现有六个内置 Source 保留内置形态。新增 HTTP JSON Poller、PostgreSQL 和 S3 兼容对象存储先以官方插件交付。Go 和 Node.js SDK 通过本机 API 驱动 Standalone Runtime，按候选版本完成安装和运行验收。公开 Go Modules 与 npm Registry 的安装验证随公开发布进行。 [M1 签收条件](docs/m1-execution.md#m1-签收条件)

| 阅读入口 | 用途 |
| --- | --- |
| [产品规格](docs/product-spec.md) | 明确首批用户、产品形态、代表工作流和价值验证 |
| [阶段路线图](docs/roadmap.md) | 评审四个阶段的交付物、依赖、退出条件和投入 |
| [Monorepo 架构](docs/architecture.md) | 查看 Rust 工作区、Go 与 Node.js SDK、插件协议的仓库布局和依赖边界 |
| [首期运行时规格](docs/runtime-spec.md) | 对齐 DataRecord、配置、插件、确认与恢复语义 |
| [跨平台插件系统设计](docs/plugin-system-design.md) | 查看 CLI、桌面、服务端和移动端的插件部署与验收计划 |
| [自托管 HTTPS 网关](examples/server/README.md) | 从远端启停 Pipeline、查询状态和分页读取记录 |
| [Gmail OAuth 配置](examples/official/gmail/README.md) | 配置 Google Cloud、授权测试邮箱并验证同步 |
| [Telegram Bot 配置](examples/official/telegram_bot/README.md) | 创建测试 Bot、保存 Token 并验证同步 |
| [M1 实施与验收](docs/m1-execution.md) | 按工单实施、复现异常、收集发布证据 |
| [M1 验收记录](docs/m1-verification.md) | 核对本地测试、真实联调和发布证据 |

已有发行候选包时，按包内的 [Quickstart](QUICKSTART.md) 运行离线样例和外部插件模板。

## 从源码运行

需要 Rust 1.89 以上及 Cargo。运行外部插件样例还需要 Python 3。

本地开发可以使用根目录的 `Makefile` 统一调用命令。需要 `make`；样例结果校验使用 SQLite CLI，控制 API 调试使用 curl。输入 `make` 或 `make help` 查看按运行、调试、测试和质量检查分类的命令：

| 场景 | 快捷命令 |
| --- | --- |
| 运行并校验离线样例 | `make demo` |
| 运行并校验 Python 插件样例 | `make plugins` |
| 启动本机控制 API，等待手动启动 Pipeline | `make serve` |
| 在另一个终端查看状态、启动或停止 Pipeline | `make status` / `make start` / `make stop` |
| 运行全部 Rust 测试，默认跳过真实服务测试 | `make test` |
| 仅运行 CLI 验收测试 | `make test-cli` |
| 筛选一个 CLI 测试 | `make test-cli TEST=offline_pipeline_keeps_counts_on_restart` |
| 运行本机官方 Source 集成测试 | `make test-official` |
| 编译 CLI 和官方 Source 插件 | `make build` |
| 格式化 / 格式与 Clippy 检查 | `make fmt` / `make check` |

`make demo` 和 `make plugins` 每次在 `.state/dev/` 下创建新目录，打印路径并保留输入、输出和状态，成功时校验每个目的地均为三条记录。`make serve` 复用 `.state/dev/serve/` 中的输出和状态；`make stop` 只停止 Pipeline，退出服务使用 Ctrl+C。运行命令会自动编译 Rust 改动。

控制 API 默认地址为 `127.0.0.1:7788`，默认 token `local-dev-token` 仅供本机开发使用。自定义端口或 token 时，两个终端需使用相同设置，例如 `make serve CONTROL_ADDR=127.0.0.1:7789` 与 `make status CONTROL_ADDR=127.0.0.1:7789`；token 可通过环境变量 `BOWERO_CONTROL_TOKEN` 设置。

也可以直接调用 Cargo：

```bash
cargo run --locked -p bowero -- validate examples/offline/pipeline.yaml
cargo run --locked -p bowero -- run examples/offline/pipeline.yaml --once --state-dir .state/offline
cargo run --locked -p bowero -- run examples/plugins/pipeline.yaml --once --state-dir .state/plugins
```

离线样例在 `examples/offline/output/` 写出三条 JSONL 和 SQLite 记录。插件样例通过工作区外也可运行的 Python Source 和 Sink 交付同样数量的记录。Embedded 示例与双 SDK 验收命令见实施文档。 [真实来源配置](examples/live/README.md) · [M1 验收](docs/m1-execution.md)

官方 Source 插件按平台单独打包。解包后可用包内的 `pipeline.yaml` 和 `plugin.yaml` 让已安装的 Runtime 加载相应来源。 [官方 Source 示例](examples/official/) · [构建与复验步骤](docs/m1-execution.md#发布验证矩阵)

## 产品与技术范围

目标用户、应用内复用、数据自主控制、MIT 开源、商业试点和入门指标见[产品规格](docs/product-spec.md)。集成成本按试用结果衡量，后续阶段见[四阶段路线图](docs/roadmap.md)。

首期覆盖 Message、Connector、Event Source、Event Infrastructure、自定义采集与输出，以及两种运行模式的复用。具体范围和通过标准见[运行时规格](docs/runtime-spec.md)和[M1 实施与验收](docs/m1-execution.md)。
