# Bowero PostgreSQL Snapshot Source

Set `BOWERO_POSTGRES_CONNECTION` to the connection string for an account with SELECT access to the configured table or view. Set `schema`, `table`, and `key_column` in `pipeline.yaml`. The key must be unique, non-null and represented as a JSON string or integer. Remote TCP connections use TLS and verify the server certificate against the system trust store.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --once --state-dir .state/postgres
```

Each run reads pages from a fresh read-only snapshot. On restart, Bowero scans the table again and the saved state deduplicates rows with the same key and content. A changed row creates one new version. This is a finite snapshot Source. Use one state directory per Pipeline.

## Verify pagination and repeated snapshots

Use an isolated test database. Run the following SQL as a test administrator. Replace the example password, then save the reader's connection string in a local file with mode `600`. Use a dedicated credential and percent-encode URL special characters in the password.

```sql
CREATE TABLE public.items (id BIGINT PRIMARY KEY, title TEXT NOT NULL);
INSERT INTO public.items VALUES (1, 'one'), (2, 'two'), (3, 'three'), (4, 'four'), (5, 'five');
CREATE ROLE bowero_reader LOGIN PASSWORD 'REPLACE_WITH_TEST_PASSWORD';
GRANT USAGE ON SCHEMA public TO bowero_reader;
GRANT SELECT ON public.items TO bowero_reader;
```

Set `page_size: 2` in the sample. From the plugin directory, run the following. The initial result should be five records with five distinct keys. Repeat the run with the same state and confirm both counts remain five.

```bash
export BOWERO_POSTGRES_CONNECTION="$(cat "$HOME/.config/bowero/postgres.dsn")"
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --once --state-dir .state/postgres
sqlite3 -header -column ./output/items.db "SELECT count(*) AS records, count(DISTINCT json_extract(record_json, '$.payload.id')) AS unique_keys FROM records WHERE data_type = 'postgres.row.v1';"
```

Update `title` for `id = 3` as the test administrator, then run the snapshot and query again. Expect six records and five distinct keys. If access is denied, check the selected database, schema, and table grants before retrying.
