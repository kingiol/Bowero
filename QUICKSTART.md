# Bowero Developer Preview 快速开始

选择与你的机器匹配的发行包，macOS 使用 `macos-arm64`，Linux 使用 `linux-x86_64`。解包后进入包含 `bowero` 和本文件的目录。用 `./bowero --version` 确认版本为 `0.1.0`。

## 读取第一条记录

本例使用包内的本地样本。运行命令后，用 `sqlite3` 读取一条记录，并确认总行数为 `3`。

```bash
./bowero run examples/offline/pipeline.yaml --once --state-dir .state/offline
sqlite3 examples/offline/output/activity.db 'SELECT record_json FROM records LIMIT 1;'
sqlite3 examples/offline/output/activity.db 'SELECT count(*) FROM records;'
```

再次运行同一条命令并保留 `.state/offline`，总行数仍为 `3`。对应的 JSONL 文件位于 `examples/offline/output/activity.jsonl`。

## 改写并运行外部插件

确认 `python3` 可用。复制模板到独立目录，再打开 `my-plugin/python_source/source.py`，把 `"payload": records[index],` 改为 `"payload": {"title": records[index]["title"].upper()},`。

```bash
cp -R examples/plugins my-plugin
```

保存改动后运行这条 Pipeline。内置 SQLite Sink 和外部 Python Sink 会分别写入两个数据库，SQLite 查询应包含 `MORNING NOTES`。

```bash
./bowero run my-plugin/pipeline.yaml --once --state-dir .state/my-plugin
sqlite3 my-plugin/output/activity.db "SELECT json_extract(record_json, '$.payload.title') FROM records;"
sqlite3 my-plugin/output/plugin.db 'SELECT count(*) FROM output;'
```

若要用修改后的插件重新导入同一批输入，从包内模板复制到一个新目录，在命令中同时换用新目录和新的 `--state-dir`。已有状态会保留先前处理的记录。
