# Bowero MySQL Snapshot Source 接入

准备同一构建的 Runtime 和 MySQL Snapshot Source 插件包、`sqlite3`、MySQL 命令行工具或管理界面，以及一个专用 MySQL 测试实例。进入含 `plugin.yaml`、`pipeline.yaml` 的插件目录。本例读取一张表的只读快照。 [MySQL 官方容器镜像](https://hub.docker.com/_/mysql)

## 1. 准备测试数据和只读账号

用测试实例的管理员执行以下 SQL。先替换示例密码。`127.0.0.1` 适用于 Bowero 和 MySQL 位于同一主机并通过 TCP 连接的场景。容器或远程部署时，请将账号的 Host 部分换成 MySQL 实际看到的客户端地址。

```sql
CREATE DATABASE fixture;
CREATE TABLE fixture.items (id BIGINT NOT NULL PRIMARY KEY, title VARCHAR(100) NOT NULL);
INSERT INTO fixture.items VALUES (1, 'one'), (2, 'two'), (3, 'three'), (4, 'four'), (5, 'five');
CREATE USER 'bowero_reader'@'127.0.0.1' IDENTIFIED BY 'REPLACE_WITH_TEST_PASSWORD';
GRANT SELECT ON fixture.items TO 'bowero_reader'@'127.0.0.1';
```

在 `pipeline.yaml` 中保留 `database: fixture`、`table: items` 和 `key_column: id`，将 `page_size` 改为 `2`。主键需要唯一且非空，类型用整数或字符串。把实际 DSN 保存到权限为 `600` 的 `~/.config/bowero/mysql.dsn`，格式为 `mysql://bowero_reader:PASSWORD@127.0.0.1:3306/fixture`。密码中的 URL 特殊字符需要百分号编码。远程连接使用 TLS，服务器证书应与域名匹配并受系统信任。 [MySQL 账号授权](https://dev.mysql.com/doc/refman/8.4/en/grant.html)

## 2. 运行快照并核对版本

```bash
export BOWERO_MYSQL_CONNECTION="$(cat "$HOME/.config/bowero/mysql.dsn")"
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --once --state-dir .state/mysql
sqlite3 -header -column ./output/items.db "SELECT count(*) AS records, count(DISTINCT json_extract(record_json, '$.payload.id')) AS unique_keys FROM records WHERE data_type = 'mysql.row.v1';"
```

首次应得到 `5` 条记录、`5` 个主键。保持数据不变，复用同一状态运行第二次，结果仍是 `5/5`。再用管理员执行 `UPDATE fixture.items SET title = 'three-updated' WHERE id = 3;`，运行第三次应为 `6/5`。每次从新快照扫描，已见的相同版本由 Runtime 去重。

`mysql_access` 时检查账号 Host、密码及 SELECT 授权。`upstream_unavailable` 时检查端口、证书和网络。`mysql_snapshot` 时核对表名、列名和主键类型。

```bash
sqlite3 .state/mysql/runtime.db "SELECT id, error_code FROM sources WHERE id = 'items';"
```
