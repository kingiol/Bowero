# Bowero 飞书群消息接入

准备 Bowero Runtime、Node.js 22、`sqlite3`、一个可管理自建应用的飞书测试租户，以及能转发回调的公网 HTTPS 域名。此示例将一个授权群的新消息转发给 Bowero 内置 HTTP Webhook Source，输出为 `webhook.event.v1`。

## 1. 创建应用、授权并取得群 ID

1. 在飞书开放平台创建企业自建应用，启用机器人能力。在 **权限管理** 申请「接收群聊中所有消息事件」（`im:message.group_msg`）。若测试只需 @ 机器人的消息，可改用「接收群聊中 @ 机器人消息事件」。按租户要求发布应用并完成审批，再把应用机器人加入专用测试群。 [飞书消息事件权限](https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/reference/im-v1)
2. 若群 ID 未知，在飞书 API 调试台用该应用的 `tenant_access_token` 调用「获取用户或机器人所在的群列表」接口 `GET /open-apis/im/v1/chats`。按测试群名称找到对应的 `chat_id`（以 `oc_` 开头）。查询群列表需要接口所列的群组读取权限。 [群列表接口](https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/reference/im-v1/chat/list)
3. 在 **事件与回调 → 加密策略** 设置 **Encrypt Key**，并复制 **Verification Token**。将两项分别保存到下列本机私有文件。再生成一个独立的 Bowero Webhook Token，供 Runtime 和转发器共享。 [飞书事件验签和解密](https://open.feishu.cn/document/server-docs/event-subscription-guide/event-subscription-configure-/encrypt-key-encryption-configuration-case)

```bash
(umask 077; mkdir -p "$HOME/.config/bowero"; touch "$HOME/.config/bowero/feishu.encrypt-key" "$HOME/.config/bowero/feishu.verification-token" "$HOME/.config/bowero/feishu.webhook-token")
chmod 600 "$HOME/.config/bowero/feishu.encrypt-key" "$HOME/.config/bowero/feishu.verification-token" "$HOME/.config/bowero/feishu.webhook-token"
```

用本机编辑器分别填写三个文件，每个文件只放对应值的一行。Webhook Token 可用 `openssl rand -hex 24` 生成。

## 2. 启动 Runtime 和回调入口

在仓库根目录或含 `examples/live/feishu/` 的 Runtime 解包目录打开两个终端。

终端一启动 Runtime：

```bash
export BOWERO_WEBHOOK_TOKEN="$(cat "$HOME/.config/bowero/feishu.webhook-token")"
bowero validate examples/live/feishu/pipeline.yaml
bowero run examples/live/feishu/pipeline.yaml --state-dir .state/feishu
```

终端二启动转发器：

```bash
export BOWERO_WEBHOOK_TOKEN="$(cat "$HOME/.config/bowero/feishu.webhook-token")"
export BOWERO_FEISHU_ENCRYPT_KEY="$(cat "$HOME/.config/bowero/feishu.encrypt-key")"
export BOWERO_FEISHU_VERIFICATION_TOKEN="$(cat "$HOME/.config/bowero/feishu.verification-token")"
export BOWERO_FEISHU_CHAT_ID='oc_replace_with_test_group_id'
node examples/live/feishu/relay.mjs
```

用 HTTPS 反向代理将公网 `/feishu/events` 转发到 `http://127.0.0.1:7800/feishu/events`。保持转发路径、请求头和原始请求体，Runtime 的 `7799` 只供本机访问。到 **事件与回调 → 事件配置**，选择将事件发送至开发者服务器，填入 `https://你的域名/feishu/events`。地址校验通过后，订阅「接收消息」`im.message.receive_v1` 并发布变更。改端口时同时更新代理与 `BOWERO_FEISHU_PORT`，或更新 Pipeline 与 `BOWERO_FEISHU_WEBHOOK_PORT`。 [飞书事件订阅](https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/event-subscription-guide/event-subscriptions)

## 3. 发测试消息并核对 SQLite

在目标群发送一次 `BOWERO-FEISHU-SMOKE`。如果只申请了 @ 权限，发送时也 @ 机器人。等 `output/feishu.db` 生成后，在根目录运行查询。预期为一行，群 ID 与配置一致。

```bash
sqlite3 -header -column examples/live/feishu/output/feishu.db "SELECT json_extract(record_json, '$.payload.event_id') AS event_id, json_extract(record_json, '$.payload.message.chat_id') AS chat_id, count(*) AS copies FROM records WHERE data_type = 'webhook.event.v1' AND json_extract(record_json, '$.payload.platform') = 'feishu' AND json_extract(record_json, '$.payload.message.content') LIKE '%BOWERO-FEISHU-SMOKE%' GROUP BY event_id, chat_id;"
```

用 Ctrl+C 停止 Runtime，再用同一 `.state/feishu` 启动。旧标记应仍为一条。若事件日志能重试同一个投递，可用同一 `event_id` 再验一次去重。另发的新消息会有新的事件 ID。

## 排查与范围

| 现象 | 检查项 |
| --- | --- |
| 飞书无法保存回调地址 | 核对公网证书、代理路径、转发器监听、Encrypt Key 和 Verification Token。 |
| 飞书事件日志显示 `401` | 核对当前应用的密钥、Token，以及代理有没有改写飞书签名头或原始请求体。 |
| 飞书事件日志显示 `503` | 检查 Runtime 是否运行、两个终端的 Webhook Token 是否一致，以及 Pipeline 的本机端口是否与转发器一致。转发器收到 Runtime 的 `202` 后才确认。 |
| 回调成功但查不到记录 | 核对群 ID、订阅权限、应用是否已发布，以及消息是否按权限要求 @ 了 Bot。转发器会忽略其他群和事件类型。 |

首版采集实时新消息及其附件引用。历史补采、编辑、撤回和文件下载需要单独接入。
