# Bowero S3 JSONL Source

Configure a bucket and directory prefix with `.jsonl` objects. Set `BOWERO_S3_ACCESS_KEY` and `BOWERO_S3_SECRET_KEY` for a test identity with list and read permissions. Set `endpoint` for a compatible provider, or omit it to use AWS S3. An optional `session_token` can reference a separately configured secret.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --once --state-dir .state/s3-jsonl
```

The prefix matches whole path segments. The Source lists pages and reads JSONL objects of at most 64 MiB. A restart can read the same objects again, and the Runtime deduplicates rows by object path, version or content hash, and line number. Keep the state directory when restarting. Use HTTPS outside loopback.
