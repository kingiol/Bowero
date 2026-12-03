# Bowero GitLab Issues Source 接入

准备同一构建的 Runtime 和 GitLab Issues Source 插件包，以及 `sqlite3`。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。此 Source 从 GitLab.com 读取一个项目的 Issue。 [GitLab 项目 Issue API](https://docs.gitlab.com/api/issues/#list-all-project-issues)

## 1. 准备项目

1. 在 GitLab.com 建一个专用测试项目，启用 **Issues**，创建标题为 `BOWERO-GITLAB-V1` 的 Issue。记下 Issue 页面 URL 中的编号。将 `pipeline.yaml` 的 `project` 改成完整项目路径，例如 `my-group/my-project`。验证时可临时将 `poll_interval_seconds` 设为 `10`。
2. 公共项目允许匿名读取时，删除样例中的整行 `token:`。私有项目使用对该项目有读取权限的 `read_api` Token。可在 **Settings → Access tokens** 创建项目 Token，选择能读 Issue 的角色。如果订阅不提供项目 Token，可用能读取该测试项目的账号创建 `read_api` 个人 Token。将 Token 存在权限为 `600` 的 `~/.config/bowero/gitlab.token`，启动前从文件导入。 [项目 Token](https://docs.gitlab.com/user/project/settings/project_access_tokens/) · [个人 Token](https://docs.gitlab.com/user/profile/personal_access_tokens/)

```bash
# Private project only.
export BOWERO_GITLAB_TOKEN="$(cat "$HOME/.config/bowero/gitlab.token")"
```

## 2. 运行并核对结果

```bash
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/gitlab
```

等 `output/issues.db` 生成，在另一终端进入插件目录执行查询。首次应看到一行 `BOWERO-GITLAB-V1`。在 GitLab 把同一 Issue 的标题改为 `BOWERO-GITLAB-V2`，等待下一轮。结果应有两个标题，`iid` 相同。按 Ctrl+C 停止并复用原状态启动，静置一轮后仍为两行。

```bash
sqlite3 -header -column ./output/issues.db "SELECT json_extract(record_json, '$.payload.iid') AS iid, json_extract(record_json, '$.payload.title') AS title FROM records WHERE data_type = 'gitlab.issue.v1' AND json_extract(record_json, '$.payload.title') IN ('BOWERO-GITLAB-V1', 'BOWERO-GITLAB-V2');"
```

验证分页时，可用已有超过 100 个 Issue 的测试项目，选一条较早 Issue 核对其编号是否出现。此 Source 每轮从第一页开始扫描，重启复用账本去重。

`gitlab_access` 时检查 Token、Scope 和项目可见性。`gitlab_response` 时检查项目路径、GitLab.com 端点和 Issues 功能是否启用。

```bash
sqlite3 .state/gitlab/runtime.db "SELECT id, error_code FROM sources WHERE id = 'issues';"
```
