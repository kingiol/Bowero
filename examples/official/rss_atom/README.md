# Bowero RSS/Atom Source 接入

准备同一构建的 Bowero Runtime 和 RSS/Atom Source 插件包，以及 `sqlite3`。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。这个 Source 轮询一个 RSS 2.0 或 Atom Feed，并把条目写入 SQLite。 [RSS 2.0 规范](https://www.rssboard.org/rss-specification)

## 1. 准备 Feed

把 `pipeline.yaml` 中的 `url` 换成实际 Feed 地址。先用浏览器打开地址，确认响应是 RSS/Atom XML。需要 Bearer Token 时，在 `config` 里加 `token: "${secret:RSS_TOKEN}"`，从本机私有文件将 Token 导入环境变量 `RSS_TOKEN`，远程地址使用 HTTPS。

想重复验证内容变化时，可在插件目录用以下本机 HTTP Feed。在这个终端保持服务运行，再开一个终端启动 Bowero。把 `url` 设为 `http://127.0.0.1:8800/feed.xml`，把样例的 `poll_interval_seconds` 改为 `5`。

```bash
mkdir -p feed-fixture
cat > feed-fixture/feed.xml <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel>
  <title>Bowero test feed</title>
  <link>https://example.com/</link>
  <description>Local feed fixture</description>
  <item>
    <guid isPermaLink="false">bowero-feed-01</guid>
    <title>BOWERO-RSS-V1</title>
    <link>https://example.com/bowero-feed-01</link>
  </item>
</channel></rss>
XML
python3 -m http.server 8800 --bind 127.0.0.1 --directory feed-fixture
```

## 2. 运行并核对结果

```bash
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/rss
```

等待 `output/feed.db` 生成，再到另一个终端运行以下查询。使用本机样例时，第一轮应看到一条 `bowero-feed-01` 和标题 `BOWERO-RSS-V1`。

```bash
sqlite3 -header -column ./output/feed.db "SELECT json_extract(record_json, '$.payload.id') AS upstream_id, json_extract(record_json, '$.payload.title') AS title FROM records WHERE data_type = 'feed.item.v1';"
```

把 XML 中的标题改为 `BOWERO-RSS-V2`，保留相同的 `guid`。等一个轮询周期后，同一上游 ID 应有两个版本。按 Ctrl+C 停止，再复用 `.state/rss` 启动。Feed 保持不变时，版本数保持为二。对公开 Feed，挑一条已知文章核对标题或链接，重启前后只比较该条目。

如果数据库为空，检查地址是否返回 XML、条目是否有稳定 ID 或链接，再用下面的命令查看错误码。

```bash
sqlite3 .state/rss/runtime.db "SELECT id, error_code FROM sources WHERE id = 'feed';"
```
