# Bowero Developer Preview 快速开始

选择与你的机器匹配的发行包，macOS 使用 `macos-arm64`，Linux 使用 `linux-x86_64`。Linux 包要求 glibc 2.35 或以上。解包后进入包含 `bowero` 和本文件的目录。用 `./bowero --version` 确认版本为 `0.1.0`。

## 读取第一条记录

本例使用包内的本地样本。运行命令后，用 `sqlite3` 读取一条记录，并确认总行数为 `3`。

```bash
./bowero run examples/offline/pipeline.yaml --once --state-dir .state/offline
sqlite3 examples/offline/output/activity.db 'SELECT record_json FROM records LIMIT 1;'
sqlite3 examples/offline/output/activity.db 'SELECT count(*) FROM records;'
```

再次运行同一条命令并保留 `.state/offline`，总行数仍为 `3`。对应的 JSONL 文件位于 `examples/offline/output/activity.jsonl`。

## 验证官方 JSONL 插件

在 Runtime 包旁边解开同版本的 `bowero-source-local-jsonl` 包。进入 Runtime 包目录，把下面的 `plugin_dir` 改成实际的解包路径。两次运行共用一个状态目录和同一份 Pipeline。

```bash
plugin_dir=../bowero-source-local-jsonl-0.1.0-macos-arm64
./bowero validate "$plugin_dir/pipeline.yaml"
./bowero run "$plugin_dir/pipeline.yaml" --once --state-dir .state/official-jsonl
./bowero run "$plugin_dir/pipeline.yaml" --once --state-dir .state/official-jsonl
sqlite3 "$plugin_dir/output/activity.db" 'SELECT count(*) FROM records;'
```

首次运行与重跑后，SQLite 都应有 `3` 条记录。若 `validate` 失败，先检查 `pipeline.yaml` 和 `plugin.yaml` 的相对路径。若已通过配置校验却执行失败，保留 `.state/official-jsonl` 和终端错误码，以便修复后在同一状态目录复跑。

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

## 运行 Go v2 Source 插件

安装 Go 1.23 或以上版本，从解包目录复制模板并构建可执行文件。模板只使用 Go 标准库。

```bash
cp -R examples/plugins/go_source my-go-source
(cd my-go-source && go build -o bowero-go-source .)
./bowero run my-go-source/pipeline.yaml --once --state-dir .state/my-go-source
sqlite3 my-go-source/output/activity.db 'SELECT count(*) FROM records;'
```

保留状态目录重跑后仍为 `3` 条记录。改写方法见解包目录中的 `examples/plugins/go_source/README.md`。
