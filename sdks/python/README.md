# Bowero Python SDK

Control a local Bowero Standalone Runtime from Python 3.10 or later. The client uses the Python standard library.

## Install from source

From the Bowero repository root, install into your active virtual environment.

```bash
python -m pip install ./sdks/python
```

The distribution is named `bowero-sdk` and the import is `bowero`. This repository provides the source package and installation instructions.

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

client = Client("http://127.0.0.1:7788", os.environ["BOWERO_CONTROL_TOKEN"])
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

The client returns JSON objects as dictionaries. An API error exposes `status` and `code` on `bowero.APIError`. If the API returns `410 record_cursor_expired`, begin a new read without a cursor. You can set the socket timeout in seconds with `Client(..., timeout=5)`.

## Connect to a gateway

For a self-hosted gateway, pass `mode="remote"` and an HTTPS service origin. Use a service token for lifecycle requests and a records token when reading a published record feed. TLS certificate verification uses Python's default trust store. [Gateway setup](../../examples/server/README.md)

```python
remote = Client("https://bowero.example.org:8443", service_token, mode="remote")
```

To write a Source or Sink in Python, start with the [Python plugin templates](../../QUICKSTART.md#改写并运行-python-插件).
