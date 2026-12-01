# Bowero Python SDK

Use Bowero from Python 3.10 or later. A platform wheel includes the native Runtime. Use `Client.connect()` for an HTTP connection or `Client.open()` for an in-process Pipeline.

## Install

Once the wheels are published, use the same installation for both modes.

```bash
python -m pip install bowero-sdk
```

Before publication, install from a Bowero checkout with Rust and a native build toolchain on macOS arm64 or Linux x86_64 with glibc.

```bash
python -m pip install ./sdks/python
```

The import is `bowero`. pip selects the compatible wheel when installing a published release.

## Run a Pipeline

Start a compatible Runtime in a terminal from the repository root. This example uses the bundled offline Pipeline.

```bash
export BOWERO_CONTROL_TOKEN=local-dev-token
sample_dir=$(mktemp -d)
cp examples/offline/pipeline.yaml examples/offline/input.jsonl "$sample_dir/"
cargo run --locked -p bowero -- serve "$sample_dir/pipeline.yaml" \
  --state-dir "$sample_dir/state" --no-start --records-sink database
```

In another terminal, activate the same virtual environment and set the same `BOWERO_CONTROL_TOKEN`. Call `start()`, then use `status()` to observe the Pipeline. Both `start()` and `stop()` acknowledge a transition that may still be in progress.

```python
import os

from bowero import Client

client = Client.connect("http://127.0.0.1:7788", os.environ["BOWERO_CONTROL_TOKEN"])
client.start()
print(client.status())
```

Once the SQLite Sink reports three delivered records, read a page and pass its `next_cursor` to the next request.

```python
page = client.records(limit=1)
print(page["records"])
if page["next_cursor"]:
    print(client.records(cursor=page["next_cursor"])["records"])
client.stop()
```

The client returns JSON objects as dictionaries. An API error exposes `status` and `code` on `bowero.APIError`. If the API returns `410 record_cursor_expired`, begin a new read without a cursor. You can set the socket timeout in seconds with `Client.connect(..., timeout=5)`.

## Connect to a gateway

Pass an HTTPS service origin to `Client.connect()` for a self-hosted gateway. A plain HTTP endpoint must be loopback. Use a service token for lifecycle requests and a records token when reading a published record feed. TLS certificate verification uses Python's default trust store. [Gateway setup](../../examples/server/README.md)

```python
remote = Client.connect("https://bowero.example.org:8443", service_token)
```

To write a Source or Sink in Python, start with the [Python plugin templates](../../QUICKSTART.md#改写并运行-python-插件).

## Embedded Runtime

`Client.open()` loads a Pipeline in the current process. Call `start()` to begin execution.

```python
from bowero import Client

with Client.open(config="pipeline.yaml", state_dir="state", records_sink="database") as runtime:
    runtime.start()
    print(runtime.status())
```

Use `records()` to read committed records from the selected SQLite Sink. `stop()` requests a Pipeline stop and `close()` waits for shutdown and releases the state directory. External plugins still run as child processes.
