# Bowero Telegram Bot Source 配置

准备同版本、同平台的 Bowero Runtime 和 Telegram Bot Source 插件包，以及用于核对结果的 `sqlite3`。本例通过 Telegram 的 `getUpdates` 长轮询接收 Bot 的更新，将消息记录写入本机 SQLite。 [Telegram 更新接收方式](https://core.telegram.org/bots/api#getting-updates)

## 1. 创建专用测试 Bot

1. 在 Telegram 打开官方 [@BotFather](https://t.me/BotFather)，发送 `/newbot`。
2. 按提示填写显示名，再选一个以 `bot` 结尾的用户名，例如 `MyBoweroTestBot`。如果名称已被占用，换一个用户名。
3. BotFather 会发给你 Bot 的链接和 API Token。记下 Bot 的 `@username`，把 Token 保存到本机私有文件。 [Telegram 创建 Bot 指南](https://core.telegram.org/bots/tutorial#obtain-your-bot-token) · [用户名规则](https://core.telegram.org/bots/features#botfather)

## 2. 在本机保存 Token

在终端创建一个仅本人可读写的文件。用本机文本编辑器打开该文件，粘贴一行 Token 并保存。文件内容只保留 BotFather 给你的 Token 字符串。

```bash
(umask 077; mkdir -p "$HOME/.config/bowero"; touch "$HOME/.config/bowero/telegram.token")
chmod 600 "$HOME/.config/bowero/telegram.token"
```

Token 留在本机，Pipeline 通过 `BOWERO_TELEGRAM_BOT_TOKEN` 读取。协助联调时只需提供 Token 文件路径和 Bot 的 `@username`。

## 3. 启动并验证

进入包含 `plugin.yaml` 和 `pipeline.yaml` 的 Telegram 插件目录。将 `bowero_bin` 改为 Runtime 的实际路径，并在同一终端运行：

```bash
export BOWERO_TELEGRAM_BOT_TOKEN="$(cat "$HOME/.config/bowero/telegram.token")"
bowero_bin='/path/to/unpacked-runtime/bowero'
"$bowero_bin" validate ./pipeline.yaml
"$bowero_bin" run ./pipeline.yaml --state-dir .state/telegram
```

`validate` 检查本地配置。启动 `run` 后，打开新 Bot 的私聊，点击 **Start**，发送一次文本 `BOWERO-TELEGRAM-SMOKE`。在另一个终端进入同一插件目录，等 `output/telegram.db` 生成后运行以下查询。该测试文本预期有一条记录。

```bash
sqlite3 ./output/telegram.db \
  "SELECT count(*) FROM records WHERE json_extract(record_json, '$.payload.message.text') = 'BOWERO-TELEGRAM-SMOKE';"
```

按 Ctrl+C 停止后，复用 `.state/telegram` 重启并再查一次。没有重新发送这条文本时，计数应保持为 `1`。Telegram 最多保留 24 小时尚未收取的更新。 [Telegram 更新保留时间](https://core.telegram.org/bots/api#getting-updates)

## 排查与更新 Token

运行后可从状态库查看 `messages` Source 的错误码。

```bash
sqlite3 .state/telegram/runtime.db "SELECT id, error_code FROM sources WHERE id = 'messages';"
```

| 现象 | 检查项 |
| --- | --- |
| 配置校验失败 | 核对 Token 文件只包含一行 Token、路径正确，并确认在启动 Runtime 的终端已经导出环境变量。 |
| `telegram_access` | 核对 Token 仍有效，并让该 Bot 只由一个 Pipeline 轮询。已配置 Webhook 的 Bot 需先结束 Webhook 集成才能使用 `getUpdates`。 [Webhook 状态](https://core.telegram.org/bots/api#getwebhookinfo) |
| 测试文本未入库 | 确认私聊的是刚创建的 Bot，已点击 **Start**，并在 Runtime 运行时发送了测试文本。再检查 `output/telegram.db` 和 Source 错误码。 |

如果 Token 已通过聊天发送或以其他方式泄露，先停止 Pipeline，在 BotFather 撤销旧 Token，再用 `/token` 为同一 Bot 生成新 Token。覆盖本机文件，重新导出环境变量，再用同一配置与状态目录启动。切换内置 Source 和官方插件时，先停止并排空待投递队列，再保留 Pipeline ID、Source 实例名、Bot、目的地及状态目录。 [Telegram Token 管理](https://core.telegram.org/bots/features#generating-an-authentication-token)
