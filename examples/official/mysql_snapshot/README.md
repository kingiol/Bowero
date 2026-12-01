# Bowero MySQL Snapshot Source

Set `BOWERO_MYSQL_CONNECTION` to a MySQL connection string for an account with read-only access. Set `database`, `table`, and `key_column` in `pipeline.yaml`. The key must be unique, non-null and represented as a JSON string or integer. Remote TCP connections use TLS. Localhost connections may use an unencrypted local server.

```bash
export BOWERO_MYSQL_CONNECTION='mysql://reader:password@127.0.0.1/activity'
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --once --state-dir .state/mysql
```

Each run reads a repeatable-read snapshot in pages. Restarting scans the table again and the saved state deduplicates rows with the same key and content. A changed row creates one new version. This is a finite snapshot Source. Use one state directory per Pipeline.
