# Bowero CLI 常驻采集设计

用户安装发布版 CLI、完成 Source 授权并配置 Pipeline 后，可以用一条命令开启后台采集。关闭终端后，Bowero 继续从 Source 受理 DataRecord 并投递到配置的 Sink。用户可以查询最新采集进度、数据位置和待处理故障。

命令与状态展示均为拟议接口。首版后台托管覆盖发布包已有的 macOS 和 Linux，Windows 纳入统一配置规范。 [发布包平台](../releases/0.1.0.md)

## 用户操作

| 命令 | 行为 |
| --- | --- |
| `bowero service install ./pipeline.yaml` | 验证 Pipeline、凭据引用和本地路径，导入到用户配置目录，注册并立即启动用户服务。用配置里的 Pipeline ID 作为服务名称。 |
| `bowero service status activity` | 显示服务和 Pipeline 状态、各 Source 的采集进度及各 Sink 的去向和积压。 |
| `bowero service logs activity --follow` | 跟踪启动、重试、停止和错误日志。 |
| `bowero service stop activity` | 优雅停止，暂停登录时的自动启动。 |
| `bowero service start activity` | 从已保存的进度启动，恢复登录时的自动启动。 |
| `bowero service restart activity` | 验证托管配置后重启正在运行的服务，应用配置或凭据更新。 |
| `bowero service uninstall activity` | 停止并移除服务注册，保留配置、状态目录和数据。 |

使用 SQLite Sink 的入门示例应展示如何从输出数据库读取最新记录。用户也可以按需要选择 JSONL 或自定义 Sink。 [现有 Sink 配置](../reference/runtime-spec.md#持久受理与交付)

```text
$ bowero service status activity

Service    running
Pipeline   degraded
Config     /Users/me/.bowero/pipelines/activity/pipeline.yaml

SOURCE          STATUS            LAST CHECK   LAST RECORD
github_issues   healthy           20s ago      3h ago
gmail           action required   6m ago       6m ago
                Authorization expired. Renew credentials, then restart.

SINK       DESTINATION                              PENDING  DELIVERED
database   /Users/me/bowero/output/activity.db      0        248
```

## 配置和本地状态

托管配置统一写到当前用户主目录下的 `.bowero`。以 Pipeline ID 为 `activity` 的配置为例。

| 平台 | 托管配置路径 |
| --- | --- |
| macOS | `/Users/<user>/.bowero/pipelines/activity/pipeline.yaml` |
| Linux | `$HOME/.bowero/pipelines/activity/pipeline.yaml` |
| Windows | `%USERPROFILE%\.bowero\pipelines\activity\pipeline.yaml` |

CLI 从操作系统取得实际用户主目录。macOS 和 Linux 使用点前缀，Windows 创建目录后设置隐藏属性。目录仅授予当前用户所需的访问权限，隐藏属性只影响显示。

导入后，托管副本是服务读取的配置。导入前该 YAML 的相对路径按原配置目录解释，导入后继续使用同一个路径基准，确保插件清单、输入文件、凭据文件和 Sink 输出位置保持原有含义。服务注册固定 CLI 可执行文件及托管配置的绝对路径。安装同 ID 的不同配置时提示冲突，避免覆盖已有配置。

默认状态目录是 `~/.bowero/pipelines/<id>/state`。从前台切换时，先停止前台实例，再用 `service install CONFIG --state-dir DIR` 指定原目录以延续 checkpoint 和待投递记录。沿用 Runtime 的目录锁，避免两个实例同时操作同一份状态。服务卸载后，用相同 Pipeline ID 和状态目录重新注册可恢复进度。 [Runtime 状态锁](../../crates/runtime/src/state.rs)

服务用现有凭据文件或显式指定的用户私有环境文件加载配置引用的值。服务注册信息、状态和日志只显示路径、引用名或可操作的错误，避免暴露凭据和记录内容。

## 进程托管与采集恢复

```text
bowero service -> OS service manager -> Bowero Runtime

Source -> Runtime -> Sink
             |
         checkpoint
```

macOS 使用当前用户的 `launchd` LaunchAgent，Linux 使用 `systemd --user`。系统负责登录启动和故障重启，Bowero Runtime 负责采集和优雅退出。异常重启限频，启动配置错误保留可查看的诊断。Windows 后台托管适配单独验收，配置目录遵循上节约定。 [Apple Launch Agents](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html) · [systemd.service](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)

关闭终端后服务继续运行。休眠或关机期间暂停采集。macOS 用户级服务在登录后恢复，Linux 若需要在无人登录时随开机启动，需要为用户启用 linger。离线后能补采的范围取决于 Source 的保留期和发送方的重试策略。 [systemd linger](https://www.freedesktop.org/software/systemd/man/256/loginctl.html)

| 场景 | 恢复行为 |
| --- | --- |
| 进程崩溃 | 系统重启进程，Runtime 沿用已有 checkpoint，并继续待确认的投递。 |
| 上游断网或限流 | 受影响的 Source 退避重试，其他 Source 继续采集。 |
| 授权失效 | 标记该 Source 需要处理。用户更新凭据后重启，从现有 checkpoint 继续。 |
| checkpoint 过期 | 按 Source 的规则重同步或提示处理，并显示可能无法补采的范围。 |
| Sink 阻塞或持续失败 | 显示积压和需处理的投递，达到容量上限时沿用 Runtime 的背压。 |
| 用户主动停止 | 停止接收并在退出窗口内处理在途任务，剩余任务由下次启动接续。 |

已受理记录的恢复和重复投递沿用 Runtime 契约。长期运行需要观察状态数据库、Sink 文件大小及可用磁盘。 [持久受理与交付](../reference/runtime-spec.md#持久受理与交付)

## 状态如何判断

`status` 同时展示系统服务状态和 Pipeline 状态。托管进程即使仍在运行，也可能有 Source 需要授权、Sink 积压或状态数据不可用。采集进程退出后，历史进度仍可展示，实时状态以系统托管器为准。

现有 Runtime 已记录最近受理时间、Source 错误码和 Sink 投递计数。首版为支持的轮询 Source 增加最近成功检查时间，成功返回空批次同样更新时间。推送型 Source 显示监听状态和最近收件时间。只执行一次的 Source 显示已完成。 [现有状态接口](../reference/runtime-spec.md#standalone-控制-api-与-sdk)

## 首版验收

1. 在 macOS 和 Linux 安装同一份持续轮询 Pipeline，检查托管副本落在对应用户的 `.bowero`。关闭启动终端后向测试上游加入新数据，确认 SQLite Sink 收到记录。
2. 用来自其他目录的配置导入，验证相对插件、凭据、输入和输出路径仍解析到原目标。验证安装同名 Pipeline 时不会覆盖配置。
3. 让测试上游先返回空批次，再断网并恢复。确认成功检查时间能推进，最近受理时间只在有记录时更新，恢复后从已有 checkpoint 继续。
4. 有待投递数据时强制终止进程，确认托管器重启后继续处理。随后主动停止，在重新登录后验证仍为停止状态。
5. 让一条 Source 的授权失效，同时给另一条 Source 提供新数据。确认报错可定位，另一条 Source 仍交付。更新凭据并重启后验证采集恢复。
6. 卸载并用原状态目录重新注册，确认托管配置、checkpoint 和已交付数据得以保留。Windows 托管适配上线前，在 Windows 验证用户主目录解析和隐藏属性。
