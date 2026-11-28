# Bowero Gmail Source OAuth 配置

准备同版本、同平台的 Bowero Runtime 和 Gmail Source 插件包，以及可打开浏览器的电脑、Python 3 和用于核对结果的 `sqlite3`。联调时使用专用 Gmail 邮箱。Bowero 请求 `gmail.readonly` 权限，样例首次同步最近 7 天的 Inbox，并将记录写入本机 SQLite。 [Gmail 权限范围](https://developers.google.com/workspace/gmail/api/auth/scopes)

## 1. 在 Google Cloud 配置 OAuth

在整个配置过程中使用同一个 Google Cloud 项目。

| 页面 | 操作 |
| --- | --- |
| API Library | 搜索 **Gmail API**，点击 **Enable**。 [Gmail API](https://console.cloud.google.com/apis/library/gmail.googleapis.com) |
| Google Auth Platform → Branding | 首次配置时点击 **Get started**，填应用名称、支持邮箱和开发者联系邮箱。 [Branding](https://console.cloud.google.com/auth/branding) |
| Google Auth Platform → Audience | 个人 Gmail 联调选择 **External**，保留 **Testing**，在 **Test users** 加入将要授权的 Gmail 地址。 [Audience](https://console.cloud.google.com/auth/audience) |
| Google Auth Platform → Data Access | 添加 `https://www.googleapis.com/auth/gmail.readonly` 并保存。 [Data Access](https://console.cloud.google.com/auth/scopes) |
| Google Auth Platform → Clients | 点击 **Create client**，应用类型选 **Desktop app**，创建后下载客户端 JSON。 [Clients](https://console.cloud.google.com/auth/clients) |

桌面授权脚本会在本机自动选择一个 `127.0.0.1` 端口接收回调。使用 **Desktop app** 客户端时，可以按上述流程直接运行。 [Google Gmail 配置步骤](https://developers.google.com/workspace/gmail/api/quickstart/python) · [桌面 OAuth 流程](https://developers.google.com/identity/protocols/oauth2/native-app)

## 2. 在本机一次性授权

解包后，进入包含 `gmail_authorize.py`、`plugin.yaml` 和 `pipeline.yaml` 的 Gmail 插件目录。将邮箱地址和下载的 JSON 路径替换成自己的值。

```bash
export BOWERO_GMAIL_ACCOUNT='mailbox@example.com'
desktop_client_json="$HOME/Downloads/client_secret_example.json"
python3 ./gmail_authorize.py "$desktop_client_json" "$BOWERO_GMAIL_ACCOUNT" ./gmail.credentials.json
```

在打开的 Google 页面选择 `BOWERO_GMAIL_ACCOUNT` 对应的账号并确认只读授权。浏览器若未自动打开，用同一台电脑打开终端显示的 URL。成功时终端会显示 `Saved local Gmail credentials with owner-only access.`。

下载的 JSON 是 OAuth 客户端配置。脚本生成的 `gmail.credentials.json` 包含可续期的凭据，并由 Pipeline 的 `credentials_file` 读取。这两个文件都应留在本机受保护的位置。若将生成文件移到服务器，在 Pipeline 中填写对应路径，并确保运行 Runtime 的账号有读取权限、文件权限为 `0600`。相对路径以 `pipeline.yaml` 所在目录为基准。

## 3. 启动并验证

给测试邮箱投递一封标题为 `BOWERO-GMAIL-SMOKE` 的邮件，确认它出现在 Inbox。继续在插件目录的同一终端运行下面的命令，将 `bowero_bin` 改为 Runtime 的实际二进制路径。

```bash
bowero_bin='/path/to/unpacked-runtime/bowero'
"$bowero_bin" --version
"$bowero_bin" validate ./pipeline.yaml
"$bowero_bin" run ./pipeline.yaml --state-dir .state/gmail
```

`validate` 检查本地配置。`run` 开始同步，样例每 60 秒轮询一次。按 Ctrl+C 停止后检查 SQLite，预期唯一标题的测试邮件计数为 `1`。复用 `.state/gmail` 重启后，已入库的同一封邮件仍应只有一条。

```bash
sqlite3 ./output/mail.db \
  "SELECT count(*) FROM records WHERE json_extract(record_json, '$.payload.subject') = 'BOWERO-GMAIL-SMOKE';"
```

## 凭据续期与排查

**External + Testing** 下，Gmail 权限的 refresh token 在 7 天后过期。届时停止 Pipeline，重跑授权命令覆盖 `gmail.credentials.json`，然后使用原来的配置和 `.state/gmail` 启动，以继续使用已有进度。计划面向长期外部用户时，根据 Google 受限权限政策确认适用的验证要求。 [Google refresh token 有效期](https://developers.google.com/identity/protocols/oauth2#expiration) · [受限权限验证](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification)

运行后可以从状态库读取 Gmail Source 的状态码。

```bash
sqlite3 .state/gmail/runtime.db "SELECT id, error_code FROM sources WHERE id = 'inbox';"
```

| 现象 | 检查项 |
| --- | --- |
| Google 拒绝授权 | 检查为同一个项目启用了 Gmail API、邮箱在 **Test users** 中，并在浏览器选择该邮箱。Workspace 账号还可能受组织的应用访问策略约束。 [OAuth 配置](https://developers.google.com/workspace/guides/configure-oauth-consent) |
| 授权脚本失败 | 确认输入 JSON 来自 **Desktop app** 客户端，浏览器与脚本运行在同一台电脑，并且已完成 Google 授权。 |
| 配置校验或启动提示凭据文件有误 | 检查 `credentials_file` 指向脚本生成的 `gmail.credentials.json`，并且运行用户可读、文件权限为 `0600`。 |
| `gmail_account_mismatch` | 用 `BOWERO_GMAIL_ACCOUNT` 对应的账号重新授权，或修正 Pipeline 中的账号。 |
| `gmail_auth_required` | 检查 Gmail API 仍已启用，并重新授权后用原状态目录启动。 |

在内置 Source 和官方插件之间切换时，先停止 Pipeline 并排空待投递队列，再保留 Pipeline ID、Source 实例名、账号和上游配置、目的地及状态目录。
