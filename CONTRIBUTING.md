# 贡献指南

欢迎提交文档修正、问题复现和代码改进。从仓库根目录运行以下命令。构建需要 Rust 1.89+、Cargo 和 C 工具链。快捷命令需要 `make`，样例校验需要 `sqlite3`，Python 插件需要 `python3`，控制 API 调试需要 `curl`。

## 本地开发

运行 `make help` 查看完整列表。

| 目标 | 命令 |
| --- | --- |
| 运行并校验离线样例 | `make demo` |
| 运行并校验 Python 插件样例 | `make plugins` |
| 构建 CLI 和官方 Source 插件 | `make build` |
| 运行 Rust 工作区测试，默认跳过真实服务测试 | `make test` |
| 运行 CLI 验收测试 | `make test-cli` |
| 运行一项 CLI 验收测试 | `make test-cli TEST=offline_pipeline_keeps_counts_on_restart` |
| 运行本机官方 Source 集成测试 | `make test-official` |
| 格式化 Rust 代码 | `make fmt` |
| 检查格式和 Clippy | `make check` |

`make demo` 和 `make plugins` 每次在 `.state/dev/` 下创建新目录，打印路径并保留输入、输出和状态。成功时每个目的地都收到三条记录。

修改 Python SDK 时，使用 Python 3.10+ 运行集成测试。

```bash
make build
BOWERO_BIN="$PWD/target/debug/bowero" PYTHONPATH=sdks/python \
  python3 -m unittest discover -s sdks/python/tests
```

### 调试本机控制 API

在第一个终端运行 `make serve`。它会复用 `.state/dev/serve/`，并等待手动启动 Pipeline。在第二个终端运行 `make status`、`make start` 或 `make stop`。`make stop` 停止 Pipeline，退出服务请在第一个终端按 Ctrl+C。

默认地址为 `127.0.0.1:7788`，默认 Token `local-dev-token` 仅供本机开发。两个终端需使用相同的 `CONTROL_ADDR` 和 `BOWERO_CONTROL_TOKEN`。

## 报告问题或提出改动

在 GitHub Issues 说明你想完成什么，并附上 Bowero 版本或 commit、操作系统、最小复现命令、预期结果和实际输出。分享配置与日志前请删除 Token、凭据和真实数据。 [GitHub Issues](https://github.com/kingiol/Bowero/issues)

提交改动时，请说明复现或验证步骤。Rust 改动可用 `make check` 和相关的测试目标验证，文档改动可按文中的命令从头走一遍。涉及运行时行为或插件协议时，可参考 [运行时规格](docs/reference/runtime-spec.md) 和 [插件协议](protocol/README.md)。
