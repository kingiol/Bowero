# M1 运行时规格

状态为待评审。以下接口、文件名和默认值用于锁定首期实施范围。

## 运行架构

```text
Embedded Rust SDK                         Standalone CLI
  load / start / status / stop              validate / run / serve
                   \                       /
                    Shared Runtime Host
             config · factories · lifecycle · secrets
                             |
                Shared Rust Pipeline Core
                             |
 Source -> DataRecord -> Processor -> SQLite outbox -> Sink workers
             ^                             |
             +----- accept / checkpoint --+
```

Embedded 由应用负责生命周期，通过 Rust SDK 加载、启停和获取状态。Standalone 使用同一 Host 与 Core。前台 `run` 适合终端或服务管理器。常驻 `serve` 加载一份本地 Pipeline，并为 Go、Node.js 和 Python SDK 提供只绑定 loopback 的控制 API。配置和连接器凭据通过本地文件与环境注入。两种入口均执行相同的校验、调度和停止流程。Standalone 控制 API 与 Webhook 输入各自监听独立地址。

支持单实例独占状态目录，输出文件也执行独占锁。两种模式可分别运行相同配置，比较结果时要分开输出目录。选一个状态目录后，可在停稳并保留相同输出位置的前提下切换启动入口。M1 支持经过 CI 验证的 macOS arm64 和 Linux x86_64。进程常驻由用户的系统服务工具管理。

## Standalone 控制 API 与 SDK

`serve CONFIG` 默认启动已加载的 Pipeline。传入 `--no-start` 时只加载配置，等待 SDK 启动。停止 Pipeline 后 `serve` 保持监听，允许同一配置再次启动。配置与插件入口由启动时的本地文件确定。控制 API 管理这一条已加载的 Pipeline。

| 接口 | 行为 |
| --- | --- |
| `GET /healthz` | Host 就绪时返回 200，初始化或关闭时返回 503。响应仅包含就绪状态。 |
| `GET /v1/status` | 返回 `pipeline_id`、`phase`、各 Source 最近受理时间、过滤计数与错误代码，以及各 Sink 的 pending、delivered、needs_attention 计数、错误代码和首个需处理的 delivery ID。状态包括 `stopped`、`starting`、`running`、`degraded`、`stopping`、`failed`。 |
| `POST /v1/pipeline/start` | 请求启动已加载的 Pipeline。已启动时返回 200，受理启动时返回 202，停止中的冲突请求返回 409。 |
| `POST /v1/pipeline/stop` | 请求优雅停止 Pipeline。已停止时返回 200，受理停止时返回 202，启动中的冲突请求返回 409。 |

启停请求不携带配置。重复同方向请求在进行中返回 202 并复用当前操作。SDK 将 200 与 202 视为成功，并通过状态接口查询最终结果。各 `/v1/` 请求使用 `Authorization: Bearer`，服务端凭据从 `BOWERO_CONTROL_TOKEN` 读取。缺少服务端凭据时 `serve` 拒绝启动。API 错误 JSON 由 `code` 与脱敏的 `message` 组成，至少包括 `unauthorized`（401）和 `lifecycle_conflict`（409）。控制凭据不会默认传入子进程。

Python 和 Node.js 用 `Client.connect()` 创建控制客户端，Go 使用 `bowero.Connect`。Go SDK 提供 `Status(ctx)`、`Start(ctx)`、`Stop(ctx)`。Node.js SDK 提供 `status(options)`、`start(options)`、`stop(options)`，支持 `AbortSignal`。[Python SDK](../../sdks/python/README.md) 提供同步的 `status()`、`start()`、`stop()` 和 `records()`，通过客户端的 `timeout` 设置网络套接字超时。三个 SDK 使用同一套 HTTP API。请求已被 Host 受理时，即使客户端超时，已开始的状态迁移也会继续，调用者可以重新查询状态。

桌面宿主可传入 `--listen 127.0.0.1:0 --no-start --supervised`。监听就绪后，`stdout` 输出一行 `{"event":"ready","address":"127.0.0.1:PORT"}`。宿主关闭子进程 stdin 后，Runtime 停止接收控制请求并执行优雅停机。

`--records-sink NAME` 为选定的内置 SQLite Sink 启用 `GET /v1/records`。可选 `limit` 为 1 到 100，默认 50。响应包含 `records` 与 `next_cursor`。后续请求以 `cursor` 返回上次值。响应受字节上限限制，页内记录数可少于 `limit`。空页可以保留游标供下次轮询。游标所指记录被清除或所属序列已更换时，用 `410 record_cursor_expired` 提示客户端重新同步。 [自托管 HTTPS 网关](../../examples/server/README.md)

## 来源与目的地

| 来源类别 | 当前内置 Source Type | 边界和确认策略 |
| --- | --- | --- |
| 即时消息 | `telegram_bot` | Bot API long polling。按返回顺序受理，只有前序批次全部受理后，才以对应更高 offset 确认。重启时，已保存超过 24 小时的 offset 按过期处理，从平台当前待收记录重新开始。测试机器人用一个消费者。覆盖 Bot 可接收的更新及其中的附件元数据。 [Telegram Bot API](https://core.telegram.org/bots/api#getupdates) |
| 业务 SaaS | `github_issues` | 一个公开仓库的 Issues 定期分页读取，过滤 PR，使用 `issue.id` 与所选稳定业务字段哈希区分内容版本。用于初始读取和周期刷新，遇限流按响应提示退避。实时变更、删除追踪和完整历史由单独连接器设计处理。 [GitHub Issues REST API](https://docs.github.com/en/rest/issues/issues#list-repository-issues) |
| 邮箱 | `gmail` | 单实例读取一个经过 OAuth 授权的 Gmail Inbox。支持近期邮件初始导入、history 增量同步与重启恢复。产出 `communication.email.v1` 记录。 |
| HTTP 推送 | `http_webhook` | loopback 输入，要求配置的 Bearer token 和请求 `Idempotency-Key`。持久受理或同内容重发返回 `202`，同键异内容返回 `409`，容量不足返回 `503` 和 `Retry-After`。坏输入返回 `400`，未授权返回 `401`，超限返回 `413`。发送端负责对可重试失败用原 ID 重发。 |
| 消息队列与事件流 | `nats_jetstream` | 使用预置 stream 与 durable pull consumer、显式 ACK。以 Source Instance 和 stream sequence 去重，持久受理后 ACK，重复投递仍可 ACK。重建 stream 后使用新 Source Instance。上游保留期限纳入恢复窗口。 [NATS JetStream Pull Consumers](https://docs.nats.io/learn/jetstream/pull-consumers) |
| 本地文件 | `local_jsonl` | 离线基线与本地实例，导入固定的 UTF-8 JSONL 快照。版本用文件内容哈希标识，以哈希与行号识别记录，受理后更新读取进度。输入变化时重新导入新快照。 |

Pipeline 用 `type: external` 加载 Source 插件清单。仓库提供可独立运行的协议 v1 Python 示例和协议 v2 官方 Source。Rust 宿主也能直接注册原生 Source。 [插件协议](../../protocol/README.md) · [Bowero 词汇表](../../GLOSSARY.md)

### M1 首发新增来源

M1 首发必须覆盖九个来源类别，每类至少有一个可运行的 Source。下列三个新增 Source 作为官方插件交付，每个都配运行示例、重启恢复与去重验收。

| 来源类别 | 首发 Source | 首个可交付范围 |
| --- | --- | --- |
| 通用 HTTP API 拉取 | HTTP JSON Poller | 定时 GET 配置的端点并从 JSON 列表提取记录。按稳定业务 ID 和内容版本去重。处理超时与限流，失败后可以重试。 |
| 关系数据库 | PostgreSQL | 用只读账号对指定表或视图按唯一键排序，执行分页快照。用主键和行内容版本去重，中断重跑可重扫快照。实时 CDC 单独设计。 |
| 对象存储 | S3 兼容对象存储 | 按 bucket 和 prefix 分页列举并读取 JSONL 对象。按对象键、内容版本和行号去重，续跑时可以重读已处理对象。 |

### M1 官方 Source 的独立部署

首发的九种 Source 都提供可独立安装的官方插件。六个现有内置 Source 保留原配置入口，并提供等价插件形态。插件由带版本的可执行文件和清单分发。用户解包后通过 Pipeline 引用清单加载到 CLI 或 Rust Embedded。两种形态共用采集逻辑和数据契约，由主 Runtime 管理受理、checkpoint 和待投递记录。每个包声明平台、兼容的 Runtime、协议版本及所需凭据。

1. 先用 `local_jsonl` 验证双形态。两种模式读同一快照应得到相同的 Source Type、记录 ID、载荷和 cursor。中断后各自可续跑。切换同一个 Source Instance 时先停止并排空待投递记录，再用既有状态续跑。
2. 拉取型代表 Source 优先复用现有游标协议。用分页失败、上游限流和两个独立 Source Instance 验证恢复与隔离。
3. Webhook 和 JetStream 的插件通过握手协商使用逐条持久受理结果，结果与提交的记录关联。Webhook 在主 Runtime 持久受理后返回 `202`，保留原有冲突、鉴权和回压响应。JetStream 在主 Runtime 持久受理后 ACK，未确认时由 broker 重投。保留既有第三方协议 v1 插件的兼容性。

### M1.1 Source 扩展

`rss_atom` 作为 M1 后的首个官方 Source 插件实现 RSS 2.0 和 Atom 定时拉取。它使用条目 ID 或链接作为稳定身份，内容摘要变化时生成新版本，复用 HTTP 超时、限流、凭据和恢复语义。该 Source 属于后续版本候选，不改变 `0.1.0` GitHub Release 的九种 Source 范围。

`imap` 作为第二个 M1.1 官方 Source 插件使用 IMAPS 只读同步邮箱。它以 UID 和 UIDVALIDITY 保存进度，优先使用 `Message-ID` 作为邮件身份，复用 `communication.email.v1`。首版只覆盖密码认证、单一 mailbox、邮件头和解码后的文本正文。OAuth、附件下载、IDLE 推送和多 mailbox 订阅留给后续版本。

`discord` 作为 M1.1 官方 Source 插件通过 Discord Bot API 轮询单一频道。它按消息 ID 保存 cursor，按消息内容摘要区分编辑版本，产出 `discord.message.v1` 事件。设置 `edit_lookback_messages` 为 `1` 到 `100` 可额外重读频道最近的消息，补采其中已观察到的编辑版本。重读沿用记录身份和持久去重，也允许重启后补查窗口内仍可见的编辑。新消息仍由增量请求推进 cursor。该窗口无法覆盖更早的编辑、两次轮询之间的所有版本或删除事件。 [Discord Message API](https://docs.discord.com/developers/resources/message#get-channel-messages)

`gitlab_issues` 作为后续 M1.1 官方 Source 插件通过 GitLab Issues REST API 轮询单一项目。它使用项目路径和 Issue 全局 ID 读取全部状态的 Issue，按响应分页头继续读取，内容变化时产生新版本。首版覆盖项目访问令牌、分页恢复、限流和权限错误，实时事件订阅、讨论串和合并请求单独处理。

`mysql_snapshot` 作为后续 M1.1 官方 Source 插件使用只读的 MySQL Repeatable Read 快照。它按数据库、表和稳定主键分页读取行，将 MySQL 标量值转换为 JSON，按主键和行内容摘要区分记录版本。首版覆盖本地连接、远程 TLS、权限错误、重复扫描和行内容变更，CDC 与多表关联留给后续版本。

`redis_streams` 作为后续 M1.1 官方 Source 插件使用 Redis consumer group 读取单一 Stream。它先读取当前 consumer 的 pending entries，再读取新 entry，只有 Runtime 持久受理后才发送 ACK，重投通过稳定 Stream entry ID 去重。首版覆盖 group 创建、消费位置、ACK 和中断恢复，跨消费者 pending claim 留给后续版本。

`slack_messages` 作为 M1.1 官方 Source 插件通过 Slack `conversations.history` 读取单一频道。扫描期间保持增量下界固定，每页记录均持久受理后保存下一页游标。读完末页才把本轮看到的最大消息时间提交为下一轮下界。游标失效后从本轮原下界重读，按消息时间戳和内容摘要对重放去重。升级时，旧格式的在途扫描从可见历史重读，已完成的 checkpoint 沿用原下界。增量轮询不会重新发现下界之前的编辑或删除，线程回复和实时事件需要单独读取。 [Slack 频道历史](https://docs.slack.dev/reference/methods/conversations.history/) · [Slack 分页](https://docs.slack.dev/apis/web-api/pagination/)

`google_calendar` 官方 Source 插件按账号授权读取单个日历。首次扫描分页读取可见事件，后续使用 `syncToken` 读取变更。末页全部持久受理后提交 `nextSyncToken`，游标失效时重读可见历史。结果保留重复规则和例外，取消项作为变更记录写入。重读范围取决于上游可见数据，历史中已不可见的取消项无法恢复。 [接入示例](../../examples/official/google_calendar/) · [Google Calendar 同步](https://developers.google.com/workspace/calendar/api/guides/sync)

飞书群消息示例使用单群加密事件转发和现有 `http_webhook` Source。入口验证签名并解密，用事件 ID 去重，收到 Runtime 的 `202` 后再确认飞书事件。 [飞书示例](../../examples/live/feishu/)


内置 `jsonl` Sink 逐条追加完整记录，写入并同步成功后确认，允许重放造成同 ID 多行。启动时在独占锁下校验末尾，恢复可识别的未完成尾行。已结束但无法解析的记录视为文件损坏，暂停写入并报错。创建新输出文件后同步所在目录。内置 `sqlite` Sink 存一张 `records` 表，`id TEXT PRIMARY KEY`，同时保存 `source_instance_id`、`kind`、`data_type`、`ingested_at` 与完整 `record_json`。对同 ID 重放保持已有记录。两个 Sink 的业务输出独立于内部状态数据库。

### Gmail 同步与授权

1. Developer Preview 使用开发者自带的 Google Desktop OAuth Client，以系统浏览器、PKCE 和 loopback 回调授权 `gmail.readonly`。联调示例提供本机授权步骤和续期说明。运行时读取本机权限受限的 `credentials_file`，包含 `client_id`、`client_secret` 与 `refresh_token`，将 access token 保留在内存。凭据、邮件正文与邮件标题不进入日志或状态接口。access token 到期时刷新。授权撤销或 refresh token 失效时暂停该 Source，重新授权后从现有 checkpoint 恢复。 [Google Desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app) · [Gmail OAuth 权限](https://developers.google.com/workspace/gmail/api/auth/scopes)
2. 首次同步通过 `users.getProfile` 核对邮箱账号、取得邮箱的 history 基线，然后分页导入最近 `initial_sync_days` 天的 Inbox，默认 7 天。每封邮件按 Gmail `message.id` 生成稳定 ID，以 `resource` 记录保存邮件 ID、thread ID、发件人、收件人、主题、时间、正文和附件元数据。正文优先保存纯文本，HTML-only 保存未渲染文本。超长正文标记截断，记录仍遵循 Runtime 的大小限制。首期采集范围为邮件读取和附件元数据。 [Gmail 邮箱 Profile](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users/getProfile) · [Gmail 同步指南](https://developers.google.com/workspace/gmail/api/guides/sync)
3. 从基线或已持久化的 `historyId` 使用 `users.history.list` 分页拉取新进入 Inbox 的邮件。每批次完成持久受理后才保存该轮终页的 `historyId`，空的成功批次也可提交 checkpoint。中断重跑沿用上一 checkpoint 和稳定邮件 ID。邮件正文与固定头字段参与去重摘要，易变的标签和 history 游标保留在同步逻辑中。游标过期返回 404 时，记录需要重同步的状态，重新导入配置窗口内的近期 Inbox，再追赶新的增量。超过该窗口的停机期间邮件可能需要用户扩大范围后补采。 [Gmail History API](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.history/list) · [Gmail 同步限制](https://developers.google.com/workspace/gmail/api/guides/sync#limitations)

Google 将 `gmail.readonly` 划为受限权限。开发者使用自己的授权项目并遵守该项目的用户范围。外部应用处于 Testing 状态时，Gmail 授权签发的 refresh token 有七天有效期。面向公众提供统一 Bowero OAuth Client 前，由维护者核实 Google 的验证与数据处理要求。 [Gmail OAuth 权限](https://developers.google.com/workspace/gmail/api/auth/scopes) · [Google 刷新令牌有效期](https://developers.google.com/identity/protocols/oauth2#expiration)

## DataRecord 与配置

Envelope 固定承载来源、采集时间、类型和内容。首期外部协议统一使用 JSON 载荷，`kind` 支持 `event`、`resource`、`snapshot`、`change`。保留同一条记录的最初采集时间、原始已接收字段和来源键。Processor 可以丢弃或输出一条映射后的记录，映射时保留原始 `payload` 到 `raw`，固定 ID 与来源。空处理器列表直接传递。大文件引用、二进制附件下载和可选的领域 Schema 由后续版本按使用场景定义。CloudEvents 可作为事件适配器的交换格式。 [CloudEvents 规范](https://github.com/cloudevents/spec/blob/main/cloudevents/spec.md)

```json
{
  "version": 1,
  "id": "c3a76bc721b58954aaef99513253638c7a28ededf8eb7afa03b8fb9cf5344ecb",
  "pipeline_id": "activity",
  "source": {
    "plugin": "http_webhook",
    "instance_id": "activity_hook",
    "external_id": "activity-001"
  },
  "kind": "event",
  "data_type": "activity.ingested",
  "occurred_at": "2026-11-27T02:00:00Z",
  "ingested_at": "2026-11-27T02:00:01Z",
  "payload": { "title": "Imported activity" },
  "attributes": {}
}
```

- `version`、`id`、`pipeline_id`、`source`、`kind`、`data_type`、`ingested_at`、`payload`、`attributes` 必填。`occurred_at` 由数据来源在可用时提供，时间使用 RFC 3339 UTC。`raw` 仅在 Processor 改写内容时附带。
- `id` 由 Core 对 UTF-8 紧凑 JSON 数组 `[pipeline_id, source.instance_id, source.external_id]` 求 SHA-256，输出小写十六进制。相同输入的 ID 跨模式一致。切换实际账号、仓库、stream 或插件产生的 ID 命名空间时，新建 source instance。
- 记录去重摘要使用源端提交的稳定业务内容序列化，JSON 对象键递归排序。首次受理前验证同键内容，忽略重试产生的运行时采集时间。重复且同内容返回已受理。重复且不同内容对推送报冲突，对拉取源暂停并报告身份冲突。
- 初版一文件一 Pipeline，`sources` 与 `sinks` 的键是实例 ID，`type` 是组件类型。每条保留记录 fan-out 到全部 Sink。Processor 依列表顺序运行，支持内置 `filter_kind` 及 Rust 注册的 0/1 映射。Router 是 Core 的固定 fan-out 策略。StateStore 和 SecretProvider 是 Host 的内部运行支撑。
- 配置校验检查版本、组件、字段、实例名、路径冲突、模式能力与缺失凭据。相对路径以 YAML 所在目录解析。M1 使用 `${secret:NAME}` 语法引用本机同名环境变量，CLI 错误、日志和状态接口仅呈现凭据名称或错误代码。状态与 Webhook 监听地址均限制为 loopback。默认创建缺失的状态和输出父目录，状态目录及数据文件使用仅当前用户可访问的权限。发布前核查本地状态目录权限、配置文件权限与日志脱敏。

```yaml
version: 1
id: activity
sources:
  local_fixture:
    type: local_jsonl
    path: ./input.jsonl
sinks:
  archive:
    type: jsonl
    path: ./output/activity.jsonl
  database:
    type: sqlite
    path: ./output/activity.db
processors: []
```

`validate` 进行静态校验和本地预检，不消耗上游数据。启动时保存配置指纹，覆盖 Source 实例配置、处理规则、解析后的本地路径和外部插件清单及入口。带未交付任务的状态目录遇到这些绑定变化时拒绝启动。输出和输入指向同一实体文件时也会拒绝，包括硬链接别名。状态保留期间，来源命名空间变化须换实例名或状态目录。操作顺序是停止接入、检查并清空待交付任务、备份状态，再启用新配置。

早期本地候选创建的状态目录在首次加载时保留既有账本，并记录当次解析的组件绑定。

下表固定组件配置的第一版字段。默认值集中定义在组件入口，两种运行模式共用。

| 组件 | 必填 | 可选 |
| --- | --- | --- |
| `local_jsonl` | `path` |  |
| `telegram_bot` | `token`，凭据引用 | `poll_timeout_seconds`，默认 25 |
| `github_issues` | `repository`，格式为 `owner/repo` | `token`，`poll_interval_seconds` 默认 300 |
| `gitlab_issues` | `project`，格式为 `group/project` | `token`，`poll_interval_seconds` 默认 300 |
| `mysql_snapshot` | `connection`、`database`、`table`、`key_column` | `page_size` 默认 128 |
| `redis_streams` | `url`、`stream`、`group`、`consumer` | `count` 默认 100，`block_ms` 默认 5000 |
| `google_calendar` | `calendar_id`、`credentials_file` | `poll_interval_seconds` 默认 60 |
| `slack_messages` | `channel_id`、`token` | `poll_interval_seconds` 默认 30 |
| `discord` | `channel_id`、`token` | `poll_interval_seconds` 默认 30，`edit_lookback_messages` 默认 0 |
| `gmail` | `account`、`credentials_file` | `initial_sync_days` 默认 7，`poll_interval_seconds` 默认 60 |
| `http_webhook` | `listen`、`token` | `path`，默认 `/events` |
| `nats_jetstream` | `url`、`stream`、`consumer` | `credentials_file` |
| `jsonl` 与 `sqlite` | `path` |  |
| `external` | `manifest` | `config`，按协议清单的配置字段校验 |

## 持久受理与交付

1. Source 验证记录并提交上游 ID 与可选 cursor。运行时限制记录大小，使用有界输入队列。M1 的初始上限为每条记录序列化后 1 MiB、待交付和需人工处理的有效载荷合计 256 MiB 或 10,000 条记录，以先到者为准。
2. Core 先识别已受理 ID，再处理新记录。在一个 SQLite 事务中写入受理 ID、摘要、处理结果、每个 Sink 的 delivery 行和可用 checkpoint。合法过滤结果也提交受理与 checkpoint，计入 `filtered`。重复记录沿用已有交付，允许同一来源按正确顺序提交有效的新 cursor。拉取与推流按每个源实例串行推进确认位置。SQLite 状态库使用本机文件系统、WAL 和 `synchronous=FULL`。只有事务成功才允许提交上游确认。 [SQLite synchronous](https://www.sqlite.org/pragma.html#pragma_synchronous)
3. Sink worker 写自己的投递，状态独立更新为 `pending`、`delivered` 或 `needs_attention`。重试采用有上限的指数退避，初始 1 秒、封顶 60 秒。连续 10 次失败或遇永久性错误时标为 `needs_attention`，保留载荷与原因。运维修复后在 Runtime 停止时通过 CLI 把对应 delivery 置回 pending 并重置本轮重试计数。
4. 目的地写成功、状态更新前崩溃时，同 ID 可能重投。SQLite Sink 以主键幂等，JSONL 消费者按 ID 去重，自定义 Sink 声明幂等策略。重启时仅调度尚未确认的目的地。已交付记录可释放 outbox 载荷，受理 ID 和摘要在状态目录生命周期内保留。长期开机时监控元数据体积和可用磁盘。
5. 容量不足时暂停拉取与 broker fetch，HTTP 返回可重试失败。重复请求先查受理台账，允许已有记录正常确认。磁盘满、事务失败时停接收并显示错误，待修复后恢复。优雅停止先停止接收并完成在途提交，在指定时限后把未完成任务留给下次启动。

交付契约适用于运行时已持久受理且本地状态仍可用的记录。上游可重放性受平台保留期和发送者重试限制。持续失败由运维修复。全局记录顺序、目的地之间的原子提交以及 exactly-once 留待独立设计。

## 插件与宿主契约

插件与内置组件使用同一工厂注册、Pipeline 实例配置、校验、交付和状态逻辑。一个应用可创建同类型的多个实例。Rust SDK 提供加载、启动、读取状态和停止四个宿主操作，原生工厂支持 Source、Processor、Sink。M1 的外部进程角色为 Source 与 Sink。第一个可运行切片用工作区外的外部 Source 与 Sink 验证入口。Rust 生命周期实现与 CLI 信号处理共用 Host 的停止路径。

Rust 宿主先在 `Registry::default()` 上注册工厂，再将 Registry 传给 `LoadedPipeline::load`。原生 Source 可通过 `SourceContext::accept` 一并提交记录和 cursor。原生 Sink 写入成功后返回 `Ok(())`，需要重试时用同一 `delivery_id` 识别重复写入。用 `cargo test --locked -p bowero-runtime --test native_plugins` 验证三种角色、来源实例隔离和重启恢复。 [原生插件用例](../../crates/runtime/tests/native_plugins.rs)

外部程序由显式路径、参数数组和配置启动，执行时直接传递参数。用 JSON-RPC 2.0 请求响应，每行一条 JSON，`stdout` 专用于协议，`stderr` 由宿主限制体积并默认隐藏正文。每个子进程单次仅一条在途请求。首次请求 `initialize` 交换 `protocol_version: 1`、角色和组件配置，版本或角色不匹配立即终止。宿主限制每帧 4 MiB，默认单次调用 5 秒超时。超时、非法帧或异常退出清理子进程，将错误映射到该组件。 [JSON-RPC 2.0](https://www.jsonrpc.org/specification)

| 操作 | 输入与结果 |
| --- | --- |
| `initialize` | 入参带协议版本、角色和配置，插件回传相同版本、角色与组件名称 |
| `source.next` | 入参含最近已提交的 cursor，可空。返回 `record` 与下一 cursor，或仅返回状态 `idle` / `eof`。Source 可重放且只读，下一次调用使用 Core 最后已提交的 cursor。 |
| `sink.write` | 入参为 `record` 与稳定的 `delivery_id`，返回 `committed`、`retryable_error` 或 `permanent_error` 与机器可读错误码 |
| `shutdown` | 插件释放资源并返回确认，超时后由 Host 结束进程 |

外部 Source 提交的 `record` 含 `external_id`、`kind`、`data_type`、`payload`，可加 `occurred_at` 和 `attributes`。宿主负责填充记录版本、来源标识、Pipeline ID、记录 ID 与采集时间。Sink 在输出持久完成后返回 `committed`，`delivery_id` 在同一记录和目的地的重试之间保持一致。

最小清单包含 `type`、版本、角色、协议版本、入口、参数、配置字段和需要的凭据名称。Pipeline 中的 `manifest` 路径相对于 Pipeline 文件解析，清单中的相对可执行入口相对于清单文件解析，以便插件目录整体移动。外部 Source 的 `source.plugin` 使用清单中声明的组件类型。Host 启动进程时清空继承环境，仅传递运行所需白名单和为该插件显式配置的凭据。只运行使用者信任的程序。网络与文件访问权限由操作系统账号和部署约束决定，插件清单提供可审查说明。

[文档索引](../README.md) · [M1 实施与验收](../milestones/m1/execution.md)
