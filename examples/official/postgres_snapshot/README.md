# Bowero PostgreSQL Snapshot Source

Set `BOWERO_POSTGRES_CONNECTION` to the connection string for an account with SELECT access to the configured table or view. Set `schema`, `table`, and `key_column` in `pipeline.yaml`. The key must be unique, non-null and represented as a JSON string or integer. Remote TCP connections use TLS and verify the server certificate against the system trust store.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --once --state-dir .state/postgres
```

Each run reads pages from a fresh read-only snapshot. On restart, Bowero scans the table again and the saved state deduplicates rows with the same key and content. A changed row creates one new version. This is a finite snapshot Source. Use one state directory per Pipeline.
