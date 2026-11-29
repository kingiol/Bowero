# Bowero 快速开始

离线样例将三条本地记录写入 SQLite 和 JSONL，无需账号、Token 或外部服务。根据你手头的文件，选择[从源码运行](#从源码运行)或[使用已有的 Runtime 包](#使用已有的-runtime-包)。用 `sqlite3` 检查结果。

## 运行离线样例

### 从源码运行

需要 Git、Rust 1.89+、Cargo 和 C 工具链。如果已克隆仓库，直接在仓库根目录运行 Cargo 命令。首次运行会编译 CLI。

```bash
git clone https://github.com/kingiol/Bowero.git
cd Bowero
cargo run --locked -p bowero -- run examples/offline/pipeline.yaml --once --state-dir .state/offline
```

### 使用已有的 Runtime 包

macOS Apple Silicon 使用 `macos-arm64`，Linux x86-64 使用 `linux-x86_64`，Linux 包要求 glibc 2.35 或以上。解包后进入包含 `bowero` 和本文件的目录，再运行：

```bash
./bowero --version
./bowero run examples/offline/pipeline.yaml --once --state-dir .state/offline
```

## 读取第一条记录

在运行样例的同一目录执行：

```bash
sqlite3 examples/offline/output/activity.db 'SELECT record_json FROM records LIMIT 1;'
sqlite3 examples/offline/output/activity.db 'SELECT count(*) FROM records;'
wc -l < examples/offline/output/activity.jsonl
```

第一条查询会显示一条 JSON 记录，其中 `source` 标识来源，`payload` 包含样本内容。后两条命令应各输出 `3`。保留 `.state/offline`，再次运行所选路径的 `run` 命令，两处计数仍应为 `3`。

## 试用插件

下文以包内的 `./bowero` 为例。从源码运行时，在仓库根目录将命令开头的 `./bowero` 换成 `cargo run --locked -p bowero --`。

### 验证官方 JSONL 插件

此示例需要与 Runtime 同平台、同版本的 `bowero-source-local-jsonl` 包。解包后，将 `plugin_dir` 改成插件包的实际路径。两次运行共用一个状态目录和同一份 Pipeline。

```bash
plugin_dir=../bowero-source-local-jsonl-0.1.0-macos-arm64
./bowero validate "$plugin_dir/pipeline.yaml"
./bowero run "$plugin_dir/pipeline.yaml" --once --state-dir .state/official-jsonl
./bowero run "$plugin_dir/pipeline.yaml" --once --state-dir .state/official-jsonl
sqlite3 "$plugin_dir/output/activity.db" 'SELECT count(*) FROM records;'
```

首次运行与重跑后，SQLite 都应有 `3` 条记录。若 `validate` 失败，先检查 `pipeline.yaml` 和 `plugin.yaml` 的相对路径。若已通过配置校验却执行失败，保留 `.state/official-jsonl` 和终端错误码，以便修复后在同一状态目录复跑。

### 改写并运行 Python 插件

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

### 运行 Go v2 Source 插件

安装 Go 1.23 或以上版本，从当前目录复制模板并构建可执行文件。模板只使用 Go 标准库。

```bash
cp -R examples/plugins/go_source my-go-source
(cd my-go-source && go build -o bowero-go-source .)
./bowero run my-go-source/pipeline.yaml --once --state-dir .state/my-go-source
sqlite3 my-go-source/output/activity.db 'SELECT count(*) FROM records;'
```

保留状态目录重跑后仍为 `3` 条记录。改写方法见 [Go Source 插件示例](examples/plugins/go_source/README.md)。
