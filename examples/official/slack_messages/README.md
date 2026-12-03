# Bowero Slack Messages Source 接入

准备同一构建的 Runtime 和 Slack Messages Source 插件包、`sqlite3`，以及允许安装测试应用的 Slack 工作区。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。

## 1. 创建 Slack 应用并读取频道

1. 在 Slack 的应用管理界面创建应用并选择测试工作区。在 **OAuth & Permissions → Bot Token Scopes** 添加 `channels:history`（公开频道）或 `groups:history`（私有频道）。点击 **Install to Workspace**，完成审批流程，保存 Bot User OAuth Token（通常以 `xoxb-` 开头）。修改 Scope 后重新安装。 [创建 Slack 应用](https://docs.slack.dev/quickstart/) · [历史接口与权限](https://docs.slack.dev/reference/methods/conversations.history/)
2. 在测试频道用 `/invite @应用名` 把 Bot 加入频道。从频道详情复制频道 ID，填入 `pipeline.yaml` 的 `channel_id`。把 Token 保存到以下私有文件。

```bash
(umask 077; mkdir -p "$HOME/.config/bowero"; touch "$HOME/.config/bowero/slack.token")
chmod 600 "$HOME/.config/bowero/slack.token"
```

## 2. 首次同步、分页和停机续采

在启动前往频道发送一条顶层消息 `BOWERO-SLACK-FIRST`，然后运行：

```bash
export BOWERO_SLACK_TOKEN="$(cat "$HOME/.config/bowero/slack.token")"
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/slack
```

在另一个终端进入插件目录，等 `output/messages.db` 生成后查询。首次应看到一条 `BOWERO-SLACK-FIRST`。

```bash
sqlite3 -header -column ./output/messages.db "SELECT json_extract(record_json, '$.payload.text') AS text, count(*) AS copies FROM records WHERE data_type = 'slack.message.v1' AND json_extract(record_json, '$.payload.text') IN ('BOWERO-SLACK-FIRST', 'BOWERO-SLACK-OFFLINE') GROUP BY text;"
```

按 Ctrl+C 停止，再向同一频道发送 `BOWERO-SLACK-OFFLINE`。复用 `.state/slack` 重启后，两条标记应各出现一次。若还要验收断点分页，用有超过 200 条可读顶层消息的测试频道，从干净状态开始，选一条较旧消息作标记。在下面状态查询显示 `object` 时停止，再重启并核对较旧标记仍能入库。下一页游标在整页持久受理后保存，游标过期时从本轮原下界重读。 [Slack 分页说明](https://docs.slack.dev/apis/web-api/pagination/)

```bash
sqlite3 -header -column .state/slack/runtime.db "SELECT id, error_code, json_type(cursor, '$.scan') AS scan_state FROM sources WHERE id = 'messages';"
```

## 排查与范围

- `slack_access` 时核对 Token、Scope、安装审批及 Bot 是否已加入频道。`rate_limited` 时让 Runtime 按平台提示退避。 [Slack API 限流](https://docs.slack.dev/apis/web-api/rate-limits/)
- 历史轮询会获取已授权的频道顶层消息。已经越过同步下界的编辑、删除和线程回复需另行接入。
- 旧版未完成的扫描在升级后会重读可见历史。旧版已完成的 checkpoint 沿用原下界；此前更早的缺口需要单独补采。
