# Go Source plugin

This example builds a standalone Source plugin with Go 1.23 or newer. It uses the standard library and builds without network access.

Copy this directory to a writable location. From the copy, build the executable named in `plugin.yaml`:

```sh
go build -o bowero-go-source .
bowero validate pipeline.yaml
bowero run pipeline.yaml --once --state-dir state
sqlite3 output/activity.db 'SELECT count(*) FROM records;'
```

Use the absolute path to `bowero` if it is outside your `PATH`. The example writes three records to SQLite and JSONL. Run it again with the same state directory to verify that the outputs still contain three records.

For your own Source, choose a type in `plugin.yaml` and use the same name in the initialization response. Replace the sample records in `main.go` with your upstream reader. Keep record IDs stable across retries and pass the next cursor with its record. For an upstream that requires ACKs, wait for `source.accept` to succeed before acknowledging. Keep stdout reserved for protocol messages and write diagnostics to stderr.

The sample hashes its configured records to identify an immutable snapshot. A changed array starts a new snapshot. Use an upstream identity and cursor appropriate to your Source when adapting the example.
