# Hybrid 文档进度

- 2026-11-27 检查工作区和规划上下文，进入会话提取。
- 2026-11-27 读取来源并核对技术依赖文档，完成产品规格、路线图和交付入口。
- 2026-11-27 完成 M1 运行时规格、实施工单和发布验收矩阵，进入交叉核对。
- 2026-11-27 验证 5 份交付文件、17 个内部链接、Shell 语法、YAML 和 JSON 解析、记录 ID、SQLite 查询以及工单和验收编号。
- M1 实施已建立 Cargo 工作区、Rust Embedded/CLI、SQLite outbox、原生注册与进程插件、五个来源实现及 Go/Node 客户端。双端编译通过，离线与外部插件三项 CLI 验收通过。修正 macOS SQLite 输出锁与数据库 VFS 锁冲突，改用独立锁文件。下一步验证真实 SDK、状态故障、联调与发布。
- M1 代码已接入全部七个工单的本地交付；离线双入口、故障恢复、真实 GitHub 与 JetStream、真实本机 Webhook、Go/Node SDK、Rust crate 打包、macOS 发布归档与本地 SDK 安装均取得证据。实名账号授权、试用、Linux 原生 CI 与公开包安装仍待验证。证据与限制见 docs/milestones/m1/verification.md。
- M1 续验：GitHub 限流时保留当前页，新增分页回归用例并通过真实 Issues 联调。macOS arm64、Linux x86_64 均已产出候选归档。Linux Rust 1.89 容器 19 项测试通过，断网双入口与重跑实测一致。公开 SDK 安装脚本已用同版本本地候选与两个独立项目验证，Go Proxy 和 npm Registry 尚未提供待发版本。
- M1 再验：配置指纹覆盖实际解析路径和外部插件绑定。新增软链接改指、清单变更、输入输出硬链接三例。两平台各通过 22 项测试并重建归档，Linux 断网下双入口同结果。用旧 Linux 候选产生的积压验证了新版保留并恢复既有账本。真实 Gmail/Telegram 授权、三人试用和公开发布条件连续三轮未变化。
- M1 发布候选补齐两平台各 212 项 Cargo 依赖的许可证和声明，重打包后归档校验与可执行文件字节比对通过。Gmail 模拟验收覆盖失效游标重启和去重，macOS 22 项测试、Clippy 与 workflow 静态检查通过。真实邮箱、Bot、公开注册表安装和试用仍待验收。
- M1 候选包加入解包即用的 Quickstart 和独立外部插件模板。两平台重新解包验证重跑与插件改写，Linux 容器关闭网络。Go 从隔离 Git 标签按版本安装，Node 从 npm tarball 安装并通过 TypeScript strict 检查，两套 SDK 均驱动 Runtime 完成双目的地交付。Go Module Proxy 和 npm Registry 上的候选版本仍未发布。
- M1 Gmail 联调改为分阶段确认邮箱收件，保证增量邮件在 Runtime 停止期间到达。用模拟上游验证同一 SQLite 状态的有效游标恢复、失效游标重同步和去重；22 项测试通过。另验证无交互输入时用例会在启动 Runtime 前退出，并用 SQLite 独立连接验证重启检查点探针。真实账号与公开发布条件尚未变化。
- 本地 `main` 上创建首个候选提交 `fd4dbca`。22 项 Rust 测试、双 SDK 实机测试和 workflow 静态检查通过。私有会话引用和实施笔记保留在未跟踪的本地 `.planning/`。远端尚无分支或发布标签。
- 候选提交 `a61cb93` 补齐原生 Source、Processor、Sink 的公开 SDK 回归及 Rust 源码包许可证。23 项 Rust 测试和源码包构建验证通过，独立 Cargo 项目从解包后的 SDK 复验通过。源码包记录同一提交。发布授权和真实测试账号输入尚未就绪。
- 产品负责人确认 HTTP JSON Poller、PostgreSQL、S3 兼容对象存储与官方 Source 插件化属于 M1 首发验收。已补 M1-08 至 M1-12、A14 至 A18 和对应发布依赖。原有候选包证据保留，新范围待实现与验证。
- 九种官方 Source 和协议 v2 已实现。HTTP 限流及超时恢复、PostgreSQL 17 只读分页与重跑、RustFS 1.0.0 只读 STS 与对象版本均通过实测。Webhook 和 JetStream 注入提交前及持久受理后断连并验证去重和重投。macOS arm64 和 Linux x86_64 各 28 项自动测试通过，每个平台的 Runtime 与九个独立安装包都已验证 SHA-256 和 JSONL 双宿主加载。公开发布、真实 Gmail/Telegram、完整双形态验收和开发者试用仍待完成。
- 2026-11-30 发布范围收敛为 GitHub Release 的 Runtime 与九种官方 Source 安装包。Linux Telegram 真实联调和 Go/npm/Python 公开包发布暂缓。新增 `examples/trial`，供 Go、Node.js 和 Python 开发者使用同一离线 Pipeline 体验启动、状态查询、记录读取和停止。
