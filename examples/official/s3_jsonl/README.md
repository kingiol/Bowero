# Bowero S3 JSONL Source

Configure a bucket and directory prefix with `.jsonl` objects. Set `BOWERO_S3_ACCESS_KEY` and `BOWERO_S3_SECRET_KEY` for a test identity with list and read permissions. Set `endpoint` for a compatible provider, or omit it to use AWS S3. An optional `session_token` can reference a separately configured secret.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --once --state-dir .state/s3-jsonl
```

The prefix matches whole path segments. The Source lists pages and reads JSONL objects of at most 64 MiB. A restart can read the same objects again, and the Runtime deduplicates rows by object path, version or content hash, and line number. Keep the state directory when restarting. Use HTTPS outside loopback.

## Verify prefix filtering and restart

1. In a test bucket, use the storage console or CLI to create `inbox/a.jsonl`, `inbox/b.jsonl`, and `inbox-other/c.jsonl`. Put one JSON object followed by a newline in each file, such as `{"fixture":"a1"}`. The Source identity needs permission to list and read the objects.
2. Set `bucket`, `region`, and `prefix: inbox` in `pipeline.yaml`. Set the actual `endpoint` for an S3-compatible service or remove the sample endpoint for AWS S3. Import the access and secret keys in the same terminal from private files or a secret store.
3. From the plugin directory, validate and run the sample. Expect two rows with distinct keys under `inbox/`. Rerun with the same state and expect the same count.

```bash
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --once --state-dir .state/s3-jsonl
sqlite3 -header -column ./output/items.db "SELECT json_extract(record_json, '$.attributes.key') AS object_key, json_extract(record_json, '$.payload.fixture') AS fixture FROM records WHERE data_type = 's3.jsonl.v1';"
```

Replace the content of `inbox/a.jsonl` with a different value, such as `{"fixture":"a2"}` followed by a newline. Run it again. Expect three rows, two for `inbox/a.jsonl` and none for `inbox-other/c.jsonl`. If no objects arrive, check list/read permissions, endpoint, bucket, region and prefix.
