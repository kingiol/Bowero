# Bowero IMAP Source 接入

准备同一构建的 Runtime 和 IMAP Source 插件包、`sqlite3`，以及一个专用测试邮箱。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。此 Source 通过 IMAPS 只读采集一个邮箱文件夹。

## 1. 开启 IMAP 并配置测试邮箱

1. 在邮箱服务商的管理页启用 IMAP，确认 IMAPS 域名、端口和登录名。有双重认证的服务通常需要应用专用密码，以服务商说明为准。选用支持密码或应用密码登录的邮箱。
2. 将 `pipeline.yaml` 中的 `host`、`username` 换为实际值。`port` 缺省为 `993`，其他端口需显式配置。`mailbox` 先用 `INBOX`。使用系统信任且与域名匹配的服务器证书。 [Dovecot TLS 说明](https://doc.dovecot.org/2.4.0/core/config/ssl.html)
3. 把应用密码单独保存到权限为 `600` 的本机文件，以下用 `~/.config/bowero/imap.password`。

```bash
(umask 077; mkdir -p "$HOME/.config/bowero"; touch "$HOME/.config/bowero/imap.password")
chmod 600 "$HOME/.config/bowero/imap.password"
```

## 2. 首次采集与停机续采

给测试邮箱发送主题为 `BOWERO-IMAP-FIRST` 的纯文本邮件。在 Web 邮箱确认邮件进入 INBOX，再启动 Bowero。

```bash
export BOWERO_IMAP_PASSWORD="$(cat "$HOME/.config/bowero/imap.password")"
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/imap
```

在另一个终端进入插件目录。等 `output/mail.db` 生成后查询。第一轮应只有 `BOWERO-IMAP-FIRST`，数量为一。

```bash
sqlite3 -header -column ./output/mail.db "SELECT json_extract(record_json, '$.payload.subject') AS subject, count(*) AS copies FROM records WHERE data_type = 'communication.email.v1' AND json_extract(record_json, '$.payload.subject') IN ('BOWERO-IMAP-FIRST', 'BOWERO-IMAP-OFFLINE') GROUP BY subject;"
```

按 Ctrl+C 停止，在停机期间发送主题为 `BOWERO-IMAP-OFFLINE` 的邮件。确认进入同一 INBOX 后，复用 `.state/imap` 重启。复查应看到两个主题各一条。

## 排查

`imap_auth` 时检查登录名、应用密码及服务商的 IMAP 开关。`imap_access` 时核对文件夹名及权限。`upstream_unavailable` 时检查端口、网络及 TLS 证书。查看状态时只查询错误码，避免暴露邮件内容。

```bash
sqlite3 .state/imap/runtime.db "SELECT id, error_code FROM sources WHERE id = 'inbox';"
```
