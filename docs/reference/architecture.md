# Bowero Monorepo 架构

Bowero 提供独立运行和进程内嵌入两种模式。Go、Node.js 和 Python SDK 可以通过 HTTP/JSON 连接本机 Runtime 或自托管 HTTPS 网关，也可通过可选的原生绑定在应用进程内执行 Pipeline。Rust 应用可以直接调用 Runtime crate。

## 目录与构建

```text
Bowero/
├── Cargo.toml                  # Rust workspace
├── crates/
│   ├── runtime/                # bowero-runtime，嵌入 API 和共享核心
│   ├── embedded/               # 原生 SDK 绑定共用的嵌入宿主
│   └── cli/                    # bowero，CLI 与 Standalone HTTP API
├── sdks/
│   ├── go/                     # 独立 Go module、客户端与集成示例
│   ├── node/                   # 独立 npm package、客户端与类型声明
│   └── python/                 # Python 客户端包与集成测试
├── protocol/                   # 插件协议和控制 API 的契约测试样本
├── examples/
│   ├── offline/                # 本地离线 Pipeline
│   ├── live/                   # 五个真实来源联调配置，包含 Gmail
│   └── plugins/
│       ├── python_source/      # 可复制到独立仓库的 Source 示例
│       └── python_sink/        # 可复制到独立仓库的 Sink 示例
└── docs/
```

CLI 和 Rust Embedded SDK 共享 Runtime crate。原生 SDK 绑定另由嵌入宿主 crate 管理 Runtime 的生命周期。Go 和 Python HTTP 客户端使用各自语言的标准库，Node.js HTTP 客户端使用内置 `fetch` 并提供 TypeScript 类型声明。CI 用同一份真实 Standalone 二进制运行三个客户端的集成测试。Python SDK 支持从源码安装。 [Go SDK](../../sdks/go/README.md) · [Node.js SDK](../../sdks/node/README.md) · [Python SDK](../../sdks/python/README.md)

Go SDK 使用 `github.com/kingiol/Bowero/sdks/go` 作为拟定 module path，首发标签为 `sdks/go/v0.1.0`。推送标签后，通过公开 Go Modules 机制解析与下载。Node.js SDK 发布为公开 npm 包，版本为 `0.1.0`，维护者在发布前确认包名和写入权限。两个包须从仓库外的全新项目按版本安装，并连接相同版本的 Runtime。 [Go 模块发布](https://go.dev/doc/modules/publishing) · [Go 子目录版本标签](https://go.dev/ref/mod#vcs-version) · [公开 npm 包发布](https://docs.npmjs.com/creating-and-publishing-scoped-public-packages/)

## 调用与插件边界

```text
App (Python / Node.js / Go)
  HTTP SDK ── HTTP/JSON ──► [bowero serve process: HTTP API → bowero-runtime]
  Embedded SDK ─────────► [same app process: native binding → bowero-runtime]

Terminal ───────────────► [bowero run process: CLI → bowero-runtime]
Rust application ───────► [same app process: Rust API → bowero-runtime]

bowero-runtime ──► Component Registry ──► Built-in and registered components
                                     └──► External Host ── stdio ──► Plugin process
```

- Runtime 持有配置、组件工厂、生命周期、数据处理和交付状态。Rust 宿主、原生 SDK 绑定与 CLI 都直接调用这套 Rust 库，各自创建 Runtime 实例。
- Go、Node.js 和 Python SDK 可以请求启停、查询状态，并在启用记录接口时分页读取已交付的记录。数据经用户配置的 Sink 交付。SDK 也提供显式的嵌入入口，Python 和 Node.js 用 `Client.connect()` 连接服务，用 `Client.open()` 在进程内加载 Pipeline。Go 对应 `bowero.Connect` 和 `bowero.Open`。原生构件在构建时锁定 Runtime 版本。 [Python 嵌入](../../sdks/python/README.md#embedded-runtime) · [Node.js 嵌入](../../sdks/node/README.md#embedded-runtime) · [Go 嵌入](../../sdks/go/README.md#embedded-runtime)
- 插件是一等配置组件。内置、原生注册和外部组件走同一个注册与校验入口，共用记录、交付、状态和生命周期契约。Rust 原生支持 Source、Processor、Sink。跨进程协议 v1 支持 Source、Sink，任意能执行该协议的语言均可实现示例。
- M1 Official Source 复用现有外部 Host，独立插件包带可执行文件与清单。适配器共用采集逻辑。主 Runtime 持有 SQLite 状态，向需要上游响应的插件返回逐条持久受理结果。既有 v1 插件继续走原有接口。
- 插件协议与控制 API 各有独立版本。契约字段集中定义在运行时规格，`protocol/` 保存两边共用的请求、响应和错误样本。Rust 内部类型或状态表的变更通过公共契约兼容性验证。

M1a 验证内置与外部组件的离线运行。M1b 完成可靠交付、五个真实上游和本机控制 API。M1c 扩展到九类来源，验收独立官方插件与 Go、Node.js SDK 的候选包。公开分发和安装复验在后续发布流程执行。

[运行时规格](runtime-spec.md) · [M1 实施与验收](../milestones/m1/execution.md) · [跨平台插件系统设计](plugin-system-design.md)
