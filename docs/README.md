# Bowero 文档

第一次使用 Bowero，可以[运行离线样例](../QUICKSTART.md)。如果已经跑通样例，可以在下面找到对应的集成或参考资料。

## 使用与集成

| 我想…… | 文档 |
| --- | --- |
| 配置并验收 Source | [Source 接入与待验证清单](guides/source-onboarding.md) |
| 接入自己的数据 | [真实来源示例](../examples/live/README.md) · [官方 Source 示例](../examples/official/) |
| 把运行时嵌入 Rust 应用 | [Rust 嵌入指南](guides/embed-in-rust.md) |
| 用客户端控制独立运行的 Runtime | [Python SDK](../sdks/python/README.md) · [Go SDK](../sdks/go/README.md) · [Node.js SDK](../sdks/node/README.md) |
| 编写自己的 Source 或 Sink | [Python 插件模板](../QUICKSTART.md#改写并运行-python-插件) · [Go Source 示例](../examples/plugins/go_source/README.md) |
| 部署远程控制入口 | [自托管 HTTPS 网关](../examples/server/README.md) |
| 报告问题或贡献代码 | [贡献指南](../CONTRIBUTING.md) |

## 技术参考

| 文档 | 内容 |
| --- | --- |
| [架构](reference/architecture.md) | 仓库结构、运行模式与组件边界 |
| [运行时规格](reference/runtime-spec.md) | Pipeline 配置、DataRecord、控制 API 与交付语义 |
| [插件系统设计](reference/plugin-system-design.md) | 插件的部署、兼容与平台方案 |
| [插件协议](../protocol/README.md) | 外部 Source 和 Sink 与 Runtime 的通信契约 |
| [领域词汇](../GLOSSARY.md) | Source、Source Type、Source Instance 等术语 |

## 项目规划与交付

| 文档 | 内容 |
| --- | --- |
| [产品规格](planning/product-spec.md) | 目标用户、代表场景与产品验证指标 |
| [CLI 常驻采集设计](planning/cli-background-service.md) | 后台托管、用户配置目录、采集状态与故障恢复 |
| [路线图](planning/roadmap.md) | 阶段目标、依赖与退出条件 |
| [Source 扩展目录](planning/source-catalog.md) | Source 分类、交付边界、候选连接器和准入标准 |
| [M1 实施与验收](milestones/m1/execution.md) | 验收标准、实施顺序与复验命令 |
| [M1 验收记录](milestones/m1/verification.md) | 已取得的验证证据与待完成事项 |
| [0.1.0 发布说明草案](releases/0.1.0.md) | 候选包平台、安装方法与 SDK 入口 |
| [仓库维护约定](agents/) | 领域文档、工单和分诊规则 |
