# Bowero Discord Source 接入

准备同一构建的 Runtime 和 Discord Source 插件包、`sqlite3`，以及一个可管理应用权限的 Discord 测试服务器。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。

## 1. 创建测试 Bot 并授权

1. 在 Discord Developer Portal 创建应用。打开 **Bot**，生成 Bot Token，并在 **Privileged Gateway Intents** 开启 **Message Content Intent**。你的应用若需要审核，先完成权限申请。 [Discord Bot 设置](https://docs.discord.com/developers/quick-start/getting-started) · [消息内容权限](https://docs.discord.com/developers/resources/message#message-object)
2. 在 **Installation** 为 **Guild Install** 配置 `bot` scope。用安装链接把 Bot 加到测试服务器，并确保它在目标文本频道拥有 **View Channel** 和 **Read Message History**。读取场景不需要发消息权限。 [Discord 安装与授权](https://docs.discord.com/developers/quick-start/getting-started)
3. 在 Discord 客户端开启 **Developer Mode**，右键测试频道，选择 **Copy Channel ID**。把 ID 作为带引号的字符串填进 `pipeline.yaml` 的 `channel_id`。保留样例的 `edit_lookback_messages: 100`。将 Bot Token 存入权限为 `600` 的 `~/.config/bowero/discord.token`。

```bash
(umask 077; mkdir -p "$HOME/.config/bowero"; touch "$HOME/.config/bowero/discord.token")
chmod 600 "$HOME/.config/bowero/discord.token"
```

## 2. 启动并检查编辑与重启

```bash
export BOWERO_DISCORD_BOT_TOKEN="$(cat "$HOME/.config/bowero/discord.token")"
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/discord
```

1. 用测试用户在目标频道发送 `BOWERO-DISCORD-V1`。等 `output/discord.db` 生成并查到第一条后，编辑原消息为 `BOWERO-DISCORD-V2`。等下一轮轮询，查询应显示同一 `message_id` 下的两个版本。
2. 按 Ctrl+C 停止。在停机期间发送一条新消息 `BOWERO-DISCORD-OFFLINE`。复用 `.state/discord` 重启，查询应多一个消息 ID，原来的两行仍各一条。

```bash
sqlite3 -header -column ./output/discord.db "SELECT json_extract(record_json, '$.payload.id') AS message_id, json_extract(record_json, '$.payload.content') AS content FROM records WHERE data_type = 'discord.message.v1' AND json_extract(record_json, '$.payload.content') IN ('BOWERO-DISCORD-V1', 'BOWERO-DISCORD-V2', 'BOWERO-DISCORD-OFFLINE');"
```

## 排查与范围

`discord_access` 时检查 Token、频道 ID 和 Bot 的频道权限。如果有记录但正文为空，检查 **Message Content Intent** 是否生效。测试编辑时应让原消息留在最近 100 条消息内。较旧的编辑、两次轮询之间的中间版本及删除事件超出此接入范围。把重读窗口设为 `0` 可关闭额外请求。 [Discord 频道消息接口](https://docs.discord.com/developers/resources/message#get-channel-messages)

```bash
sqlite3 .state/discord/runtime.db "SELECT id, error_code, json_extract(cursor, '$.last_message_id') AS last_message_id FROM sources WHERE id = 'messages';"
```
