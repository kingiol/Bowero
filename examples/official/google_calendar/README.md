# Bowero Google Calendar Source 接入

准备同一构建的 Runtime 和 Google Calendar Source 插件包，以及 Python 3、浏览器和 `sqlite3`。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。建议用专用测试日历，避免将私人日程带入测试输出。

## 1. 创建 Desktop OAuth Client

1. 在 Google Cloud 项目中启用 **Google Calendar API**。设置 OAuth 同意画面，外部应用处于测试状态时将测试账号加入 **Test users**。在 OAuth 客户端处创建 **Desktop app** 类型的客户端，下载 JSON。 [Google Desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app)
2. 在 Google Calendar 新建测试日历。从该日历的 **Settings → Integrate calendar** 复制 Calendar ID，替换 `pipeline.yaml` 的 `calendar_id`。保留样例的 `primary` 时，Source 会读取授权账号的主日历。
3. 在插件目录运行授权脚本。在浏览器选择能读取该日历的账号并同意只读事件权限。脚本把凭据保存到本机的 `calendar.credentials.json`，仅当前用户可读写。邮箱参数是登录提示，实际授权账号由浏览器选择。

```bash
python3 google_authorize.py --service calendar /path/to/desktop-client.json you@example.com calendar.credentials.json
bowero validate ./pipeline.yaml
```

从仓库源码使用时，授权脚本是 `examples/live/gmail_authorize.py`，调用参数相同。先将构建出的 `bowero-source-plugin` 放到清单旁，并在插件目录执行脚本。

## 2. 核对新增、修改、取消与恢复

在测试日历创建一个非重复事件 `BOWERO-CALENDAR-V1`，再启动 Bowero：

```bash
bowero run ./pipeline.yaml --state-dir .state/calendar
```

在另一个终端进入插件目录，等 `output/calendar.db` 生成后用下列查询核对。第一次应看到一条 `BOWERO-CALENDAR-V1`。确认首次同步已提交后，按 Ctrl+C 停止。停机时编辑原事件标题为 `BOWERO-CALENDAR-V2`，用同一状态目录重启，等第二个版本入库后再删除该事件。下一轮应为同一个 `event_id` 追加一条 `cancelled` 记录。删除通知可能没有标题，查询用已见版本的 ID 找到它。

```bash
sqlite3 -header -column ./output/calendar.db "WITH probe AS (SELECT json_extract(record_json, '$.payload.id') AS event_id FROM records WHERE data_type = 'google_calendar.event.v1' AND json_extract(record_json, '$.payload.summary') = 'BOWERO-CALENDAR-V1') SELECT json_extract(record_json, '$.payload.id') AS event_id, json_extract(record_json, '$.payload.summary') AS title, json_extract(record_json, '$.payload.status') AS status, json_extract(record_json, '$.kind') AS kind FROM records WHERE data_type = 'google_calendar.event.v1' AND json_extract(record_json, '$.payload.id') IN (SELECT event_id FROM probe);"
sqlite3 -header -column .state/calendar/runtime.db "SELECT id, error_code, cursor IS NOT NULL AS has_sync_checkpoint FROM sources WHERE id = 'calendar';"
```

再次重启且日历无变化时，三个版本的数量保持不变。同步位置在末页持久受理后提交。每个重复事件的规则和例外原样保留。 [Calendar 事件列表](https://developers.google.com/workspace/calendar/api/v3/reference/events/list)

## 排查与更换授权

`google_calendar_auth_required` 时检查授权账号、Calendar ID、API 启用状态及同意画面的权限；同一账号可重新授权并复用状态目录。出现 `google_calendar_resync_required` 时，Source 会重读可见历史并去重。重读无法恢复 Google 已不返回的取消通知。切换账号或日历时使用新的 Source Instance 和测试状态。 [Calendar 增量同步](https://developers.google.com/workspace/calendar/api/guides/sync)
