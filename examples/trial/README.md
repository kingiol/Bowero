# Bowero developer trial

This trial uses one offline Pipeline and one local Standalone Runtime. Use the matching `bowero` binary from the [v0.1.0 GitHub Release](https://github.com/kingiol/Bowero/releases/tag/v0.1.0) or build it from the repository. Go, Node.js and Python clients run the same lifecycle against that Runtime:

1. connect with a control token
2. start the Pipeline
3. wait for three SQLite records
4. read the records through the control API
5. stop the Pipeline

The trial is intentionally local. It does not require Telegram, Gmail, a database server or an object store.

## 1. Prepare the Runtime

Build Bowero from the repository root or use the matching Runtime binary from a GitHub Release.

```sh
export BOWERO_BIN=/path/to/bowero
export BOWERO_CONTROL_TOKEN=trial-token
```

From this directory, start the control API in one terminal:

```sh
"$BOWERO_BIN" serve pipeline.yaml \
  --no-start \
  --listen 127.0.0.1:7788 \
  --state-dir state \
  --records-sink database
```

Keep that terminal running while a client runs. The Runtime must use the same `BOWERO_CONTROL_TOKEN` as the client.

## 2. Run one client

Each client below should print the three record IDs and exit successfully after stopping the Pipeline.

### Go

```sh
cd go
go run .
```

The local `replace` directive lets this example run before the Go SDK is published. After publication, remove that directive and use the released `github.com/kingiol/Bowero/sdks/go` version.

### Node.js

```sh
cd node
npm install --ignore-scripts
node client.mjs
```

The local file dependency points at the SDK in this repository. After publication, replace it with the released `@bowero/sdk` version.

### Python

```sh
PYTHONPATH=../../sdks/python python3 python/client.py
```

Python uses the source SDK directly. A virtual environment is recommended for a trial installation.

## Expected result

The client should report three records with the titles `Morning notes`, `Open source issue` and `Project recap`. Re-running a client with the same `state` directory keeps the committed record count at three.

To inspect the destination after a run:

```sh
sqlite3 output/activity.db 'SELECT count(*) FROM records;'
```

The expected count is `3`.

## Trial feedback

For each developer, record the language, operating system, time to first record, whether help was needed, and the first integration issue encountered. A second run with the same state directory verifies restart behavior.


Use this checklist for each trial participant.

| Field | Value |
| --- | --- |
| Anonymous ID |  |
| Language | Go / Node.js / Python |
| Operating system and architecture |  |
| Time to first record |  |
| Help needed |  |
| First integration issue |  |
| Second run completed |  |
| Second Pipeline or Source reused within seven days |  |
