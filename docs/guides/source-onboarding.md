# Source 接入与待验证清单

下面按仓库已有证据列出待办。接入指南包含授权、配置、启动、SQLite 核对和重启步骤。配置校验和本地模拟结果与真实服务验收分别记录。 [M1 验收记录](../milestones/m1/verification.md) · [Source 扩展目录](../planning/source-catalog.md)

## 待真实服务验收

| 接入指南 | 待核对的真实行为 |
| --- | --- |
| [RSS/Atom](../../examples/official/rss_atom/README.md) | 尚无真实 Feed 接入记录。先用可控 Feed 复现版本与去重，再用实际 Feed 查一条已知文章。 |
| [IMAP](../../examples/official/imap/README.md) | 真实 IMAPS 登录、首次收信和停机期间新增邮件续采。 |
| [Discord](../../examples/official/discord/README.md) | 授权频道收消息、近期消息编辑出新版本，以及停机期间新增消息续采。 |
| [Slack Messages](../../examples/official/slack_messages/README.md) | 授权频道历史、翻页时重启，以及停机期间新增顶层消息续采。 |
| [GitLab Issues](../../examples/official/gitlab_issues/README.md) | 真实 GitLab.com 项目权限、Issue 更新和超过一页时的读取。 |
| [MySQL Snapshot](../../examples/official/mysql_snapshot/README.md) | 真实实例的只读账号、多页快照、版本去重和远程 TLS 场景。 |
| [Google Calendar](../../examples/official/google_calendar/README.md) | 真实 Desktop OAuth、授权日历的首次读取、增量修改和取消记录。 |
| [飞书群消息](../../examples/live/feishu/README.md) | 真实租户的 HTTPS 地址校验和单群加密事件投递。 |
| [Telegram Bot](../../examples/official/telegram_bot/README.md) | macOS 已实测。Linux x86_64 的 CLI 与 Rust Embedded 联调仍待补齐。 |

## 准备 Runtime 和插件

用同一构建、同一平台的 Runtime 和插件包，将 Runtime 的 `bowero` 放进 `PATH`。单独解包 Source，在含 `plugin.yaml` 和 `pipeline.yaml` 的目录执行各指南。公开 `v0.1.0` 只包含首批九种 Source。对后续增量，从同一份较新源码构建两只二进制，并复制所需样例到独立的测试目录。下面以 Discord 为例。 [公开发行范围](../releases/0.1.0.md)

```bash
cargo build --locked -p bowero
export PATH="$PWD/target/debug:$PATH"
source_example='discord'
source_dir="$(mktemp -d)"
cp examples/official/"$source_example"/{README.md,plugin.yaml,pipeline.yaml} "$source_dir/"
cp target/debug/bowero-source-plugin "$source_dir/"
cd "$source_dir"
```

从源码试 Google Calendar 时，可在离开仓库根目录前执行 `cp examples/live/gmail_authorize.py "$source_dir/google_authorize.py"`。飞书使用 Runtime 包或源码中的 `examples/live/feishu/`，按它的指南启动。Linux Telegram 使用 `linux-x86_64` 归档。Rust Embedded 联调的二进制和用例参数见 [M1 实施与验收](../milestones/m1/execution.md#cli-与示例验收)。

首次测试用独立状态目录。重启、续采和去重测试沿用同一配置、Source Instance 和状态目录。记录平台、Bowero 版本或构建提交、测试标记、预期、实际行数和脱敏错误码。

## 已有候选验收，待用公开包复验

这里用公开 Runtime 和匹配的独立 Source 包重复运行。以下操作都在各 Source 解包目录中执行，按对应 README 填写连接配置，先跑 `bowero validate ./pipeline.yaml`。 [公开包验收背景](../milestones/m1/verification.md)

| Source | 输入与操作 | 预期 SQLite 结果 |
| --- | --- | --- |
| [HTTP JSON Poller](../../examples/official/http_json_poller/README.md) | 用本机 HTTP 服务返回 `{"items":[{"id":"probe","title":"first"}]}`，路径用样例的 `/items`。采集后保持 ID，改标题为 `second`。用 `bowero run ./pipeline.yaml --state-dir .state/http-json` 启动并复用状态重启。 | `output/activity.db` 中 `http.json.v1` 有同一 ID 的两个标题，重启后仍为两条。 |
| [PostgreSQL Snapshot](../../examples/official/postgres_snapshot/README.md) | 建 `public.items` 测试表，主键用 `id`，插五行，并给专用账号授予 SELECT。设置 `page_size: 2`，用 `bowero run ./pipeline.yaml --once --state-dir .state/postgres` 连跑两次。改其中一行内容再执行一次。 | `output/items.db` 中 `postgres.row.v1` 依次为 5、5、6 条，始终为五个上游主键。 |
| [S3 JSONL](../../examples/official/s3_jsonl/README.md) | 在测试 bucket 放 `inbox/a.jsonl`、`inbox/b.jsonl` 和 `inbox-other/c.jsonl`，每个对象各一行。连接具有列举和读取权限的测试身份。用 `bowero run ./pipeline.yaml --once --state-dir .state/s3-jsonl` 执行两次，再替换 `inbox/a.jsonl` 的内容并重跑。 | `output/items.db` 中 `s3.jsonl.v1` 依次为 2、2、3 条。`attributes.key` 只出现 `inbox/` 下的两个对象。 |
| [HTTP Webhook](../../examples/official/http_webhook/README.md) | 用 `bowero run ./pipeline.yaml --state-dir .state/webhook` 启动，按包内样例发送带 Bearer Token 与 `Idempotency-Key` 的 JSON。原样重发一次，然后尝试同键不同内容。 | HTTP 依次返回 `202`、`202`、`409`。`output/webhook.db` 只保留一条。 |

可在 SQLite 中用以下查询统计记录类型和行数：

```bash
sqlite3 -header -column ./output/items.db "SELECT data_type, count(*) AS records FROM records GROUP BY data_type;"
```

对另外两个输出目录，将命令里的文件名替换为表中对应的数据库。Redis Streams 已在真实 Redis 8.12.0 做过基本联调，其他已有证据见 [Source 扩展目录](../planning/source-catalog.md) 和 [M1 验收记录](../milestones/m1/verification.md)。
