# Bowero Monorepo 架构

M1 首发包含一等公民插件、Rust Embedded SDK、Go SDK 和 Node.js SDK。接入方案按 Rust 进程内运行、Go 与 Node.js 控制本机 Standalone Runtime 设计。Go 和 Node.js 的进程内嵌入需要另行确认。

## 目录与构建

```text
Bowero/
├── Cargo.toml                  # Rust workspace
├── crates/
│   ├── runtime/                # bowero-runtime，Embedded SDK 和共享 Runtime
│   └── cli/                    # bowero，CLI 与 Standalone HTTP API
├── sdks/
│   ├── go/                     # 独立 Go module、客户端与集成示例
│   └── node/                   # 独立 npm package、客户端与类型声明
├── protocol/                   # 插件协议和控制 API 的契约测试样本
├── examples/
│   ├── offline/                # 本地离线 Pipeline
│   ├── live/                   # 五个真实来源联调配置，包含 Gmail
│   └── plugins/
│       ├── python_source/      # 可复制到独立仓库的 Source 示例
│       └── python_sink/        # 可复制到独立仓库的 Sink 示例
└── docs/
```

Rust workspace 中首期有两个生产 crate。Go SDK 在 `sdks/go/` 使用标准库 HTTP 客户端。Node.js SDK 在 `sdks/node/` 使用内置 `fetch` 并提供 TypeScript 类型声明。两种 SDK 各自测试与打包，CI 用同一份真实 Standalone 二进制运行各自的集成测试。Rust SDK 随 Runtime crate 分发。 [Go HTTP 客户端](https://pkg.go.dev/net/http#Client) · [Node.js fetch](https://nodejs.org/api/globals.html#fetch) · [Node.js 包入口](https://nodejs.org/api/packages.html#package-entry-points)

Go SDK 使用 `github.com/kingiol/Bowero/sdks/go` 作为拟定 module path，首发标签为 `sdks/go/v0.1.0`。推送标签后，通过公开 Go Modules 机制解析与下载。Node.js SDK 发布为公开 npm 包，版本为 `0.1.0`，维护者在发布前确认包名和写入权限。两个包须从仓库外的全新项目按版本安装，并连接相同版本的 Runtime。 [Go 模块发布](https://go.dev/doc/modules/publishing) · [Go 子目录版本标签](https://go.dev/ref/mod#vcs-version) · [公开 npm 包发布](https://docs.npmjs.com/creating-and-publishing-scoped-public-packages/)

## 调用与插件边界

```text
Go app ----> Go SDK -----\
                          +-- HTTP/JSON --> bowero serve --\
Node app --> Node SDK ---/                                  |
                                                            v
Rust app --> Embedded SDK --------------------------> Shared Runtime
                                                            |
                                                  Component Registry
                                                  /       |         \
                                             Built-ins  Native     External Host
                                                        plugins        |
                                                              JSON-RPC / stdio
                                                                       |
                                                               External plugins
```

- Runtime 持有配置、组件工厂、生命周期、数据处理和交付状态。Rust 宿主与 CLI 通过共享接口调用它。
- Go 与 Node.js SDK 管理 Standalone 已加载的 Pipeline，提供带类型的启停、状态和错误。数据经用户配置的 Sink 交付。历史查询与实时订阅在 M3 交付。
- 插件是一等配置组件。内置、原生注册和外部组件走同一个注册与校验入口，共用记录、交付、状态和生命周期契约。Rust 原生支持 Source、Processor、Sink。跨进程协议 v1 支持 Source、Sink，任意能执行该协议的语言均可实现示例。
- M1 Official Source 复用现有外部 Host，独立插件包带可执行文件与清单。适配器共用采集逻辑。主 Runtime 持有 SQLite 状态，向需要上游响应的插件返回逐条持久受理结果。既有 v1 插件继续走原有接口。
- 插件协议与控制 API 各有独立版本。契约字段集中定义在运行时规格，`protocol/` 保存两边共用的请求、响应和错误样本。Rust 内部类型或状态表的变更通过公共契约兼容性验证。

M1a 验证内置与外部组件的离线运行。M1b 完成可靠交付、五个真实上游和本机控制 API。M1c 扩展到九类来源，验收独立官方插件与 Go、Node.js SDK 的候选包。公开分发和安装复验在后续发布流程执行。

[运行时规格](runtime-spec.md) · [M1 实施与验收](m1-execution.md) · [跨平台插件系统设计](plugin-system-design.md)
