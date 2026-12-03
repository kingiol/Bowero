# Source 扩展目录

这份目录把 Source 按上游交互语义分组，作为连接器排期、内置与插件边界以及验收范围的共同依据。 [接入步骤与待验证清单](../guides/source-onboarding.md)

## 交付边界

| 交付形态 | 适用条件 | 当前例子 |
| --- | --- | --- |
| Runtime 内置 | 核心用户路径、低依赖、适合 Rust Embedded、需要离线或本机运行 | Local JSONL、HTTP Webhook、Gmail、Telegram、GitHub、NATS |
| 官方 Source 插件 | 服务 SDK 变化快、凭据复杂、依赖较重、需要独立发布 | PostgreSQL、S3、HTTP JSON Poller |
| 通用配置型 Source | 同一协议可以覆盖很多上游 | HTTP JSON Poller、PostgreSQL Snapshot、S3 JSONL |

新增 Source 先判断是否能由现有通用 Source 覆盖。只有游标、ACK、授权或数据模型具有专门语义时，才增加新的 Source Type。

## 分类与候选目录

| 类别 | 候选 Source | 状态 | 首选形态 |
| --- | --- | --- | --- |
| 本地文件 | JSONL、CSV、SQLite、目录扫描 | JSONL 已完成 | 内置 |
| HTTP 拉取 | JSON、RSS/Atom、GraphQL、分页 REST | JSON Poller、RSS/Atom 已完成，GraphQL 排入后续 | 通用 Source + 官方模板 |
| HTTP 推送 | Webhook、签名 Webhook、事件回调 | Webhook 已完成 | 内置 |
| 邮件 | Gmail、IMAP | Gmail、IMAP 已完成 | Gmail 内置，IMAP 官方插件 |
| 协作与通信 | Telegram、Slack、Discord、飞书 | Telegram、Slack、Discord 已实现，飞书提供实时 Webhook 示例 | 官方插件优先 |
| 开发协作 | GitHub Issues、GitLab Issues、Linear、Jira | GitHub、GitLab Issues 已完成 | 官方插件 |
| 数据库 | PostgreSQL、MySQL、SQLite、DuckDB | PostgreSQL、MySQL 已完成 | 通用 Snapshot + 官方驱动 |
| 对象存储 | S3、RustFS、MinIO、Azure Blob | S3 已完成 | 官方插件 |
| 消息系统 | NATS JetStream、Kafka、Redis Streams、RabbitMQ、MQTT | NATS、Redis Streams 已完成 | 官方插件 |
| 个人活动 | Google Calendar、CalDAV、Todoist | Google Calendar 已实现 | 官方插件 |

## 第一批排期

### S1 RSS/Atom

使用定时 HTTP 拉取，支持 RSS 2.0 和 Atom。每条记录使用稳定的 feed item ID 或链接作为身份，内容变化产生新版本。验收覆盖重复轮询、同 ID 内容变更、无 ID 条目、HTTP 失败、限流和重启。

### S2 IMAP

使用 UID 和文件夹作为读取进度。验收覆盖初始同步、停机期间新增邮件、UIDVALIDITY 变化、重复同步、凭据失败和连接重建。首版实现已进入仓库，真实 IMAPS 服务联调仍需单独安排。

### S3 Slack 或 Discord

使用服务端分页 cursor。验收覆盖频道范围、权限错误、分页恢复、限流、重复消息和消息编辑。Discord 和 Slack 首版已进入仓库，真实 Bot、App 和频道联调仍需单独安排。

Discord 提供可选的近期重读窗口，覆盖最近 1 到 100 条消息中仍可见的编辑版本。Slack 的历史轮询适合验证频道历史读取。需要实时推送时可先用 `http_webhook` 验证，需在入口完成平台验签并使用稳定的事件 ID；线程回复、删除和停机补采分别验收。 [Discord 示例](../../examples/official/discord/) · [Slack 示例](../../examples/official/slack_messages/) · [Webhook 示例](../../examples/official/http_webhook/)

### S4 GitLab Issues

复用 GitHub Issues 的分页、限流和 Issue 记录测试，单独验证项目路径、访问令牌和分页恢复。首版实现已进入仓库，真实 GitLab 项目联调仍需单独安排。

### S5 MySQL Snapshot

复用 PostgreSQL Snapshot 的只读分页和稳定主键契约，覆盖 TLS、权限错误、分页中断、重复运行和行内容变更。首版实现已进入仓库，真实 MySQL 测试库联调仍需单独安排。

### S6 Kafka 或 Redis Streams

验证消费位置、ACK、重投、重复消息和多实例竞争。Redis Streams 首版实现已进入仓库。2026-12-01 在本机 Redis 8.12.0 完成 group 创建、消息受理、ACK、停止后重启继续消费和 pending 为零的联调。跨消费者 pending claim 留给后续版本。

## Source 准入标准

每个 Source 必须提供以下内容：

- 稳定的 `external_id`
- 明确的 `data_type` 和 `Kind`
- 可恢复的 cursor、UID 或消费位置
- 上游确认发生在 Runtime 持久受理之后
- 重放幂等，内容变化生成新版本
- 限流、超时、鉴权和权限错误使用脱敏错误码
- 内置形态和插件形态使用一致的记录身份与 checkpoint 语义
- 本地模拟测试、重启测试和至少一个真实或兼容服务验收
- 配置样例、凭据字段、权限要求和回退说明

## 版本规则

新增连接器并保持现有协议和记录语义兼容时，使用 `0.1.x`。修改 Source 契约、记录身份或 checkpoint 语义时，进入 `0.2.0` 设计评审。官方插件和 Runtime 使用同一兼容版本线。
