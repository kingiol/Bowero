# Bowero

Bowero 是一个可扩展的数据运行时。你可以在同一条 Pipeline 中组合内置来源、官方 Source 插件和自己编写的 Source 插件，将数据统一成带来源标识的记录，再写入 SQLite、JSONL 或自定义目的地。Pipeline 可以通过 CLI 独立运行，也可以在 Rust 应用中嵌入运行。

```text
内置来源 / 官方 Source 插件 / 自定义 Source 插件
                       ↓
                    Pipeline
                       ↓
        SQLite / JSONL / 自定义 Sink 插件
```

目前支持本地 JSONL、HTTP Webhook、定时拉取 HTTP JSON、GitHub Issues、Gmail、Telegram Bot、NATS JetStream、PostgreSQL 快照和 S3 兼容存储中的 JSONL。接入自己的 API 或内部系统时，可以用 Python 或 Go 插件示例起步。

## 快速试用

需要 Git、Rust 1.89+、Cargo 和 C 工具链。用 `sqlite3` 检查 SQLite 输出。离线样例无需账号或 Token，首次运行会编译 CLI。

```bash
git clone https://github.com/kingiol/Bowero.git
cd Bowero
cargo run --locked -p bowero -- run examples/offline/pipeline.yaml --once --state-dir .state/offline
sqlite3 examples/offline/output/activity.db 'SELECT count(*) FROM records;'
```

预期输出为 `3`，同一批记录也写入 `examples/offline/output/activity.jsonl`。已有 Runtime 包，或想查看第一条记录并验证重跑结果，可按 [Quickstart](QUICKSTART.md) 操作。

## 接下来你想做什么？

| 我想…… | 从这里开始 |
| --- | --- |
| 接入自己的数据 | [真实来源示例](examples/live/README.md) · [官方 Source 插件](examples/official/) |
| 嵌入 Rust 应用 | [Embedded 示例](crates/runtime/examples/embedded.rs) · [独立应用集成步骤](docs/guides/embed-in-rust.md) |
| 用 Python、Go 或 Node.js 控制独立运行的 Runtime | [Python SDK](sdks/python/README.md) · [Go SDK](sdks/go/README.md) · [Node.js SDK](sdks/node/README.md) |
| 在 Python、Go 或 Node.js 进程内运行 Pipeline | [Python 嵌入](sdks/python/README.md#embedded-runtime) · [Go 嵌入](sdks/go/README.md#embedded-runtime) · [Node.js 嵌入](sdks/node/README.md#embedded-runtime) |
| 让不同语言开发者试用同一条 Pipeline | [Developer trial](examples/trial/README.md) |
| 编写自定义 Source 或 Sink | [Python Source 与 Sink 模板](QUICKSTART.md#改写并运行-python-插件) · [Go Source 示例](examples/plugins/go_source/README.md) · [插件协议](protocol/README.md) |
| 从远端控制 Runtime | [自托管 HTTPS 网关](examples/server/README.md) |
| 贡献代码或报告问题 | [贡献指南](CONTRIBUTING.md) |

## 项目状态

Bowero 处于 `0.1.0` Developer Preview 阶段，当前从源码试用。候选包平台、SDK 验证和公开发布进度见 [发布说明草案](docs/releases/0.1.0.md) 和 [M1 验收记录](docs/milestones/m1/verification.md)。

[文档索引](docs/README.md) · [MIT 许可证](LICENSE)
