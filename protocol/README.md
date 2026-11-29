# M1 protocol fixtures

The public contracts are described in the [runtime specification](../docs/reference/runtime-spec.md). The SDK control API is HTTP/JSON under `/v1/`. Plugin protocol version 1 is JSON-RPC 2.0 carried over stdin/stdout, one request and response per line. Plugin applications use stderr for diagnostics and reserve stdout for the protocol.

See the [Python Source](../examples/plugins/python_source/) and [Python Sink](../examples/plugins/python_sink/) for runnable implementations and [control-status.json](control-status.json) for the SDK status envelope.

## Source plugin protocol 2

The Runtime sends `initialize` with `protocol_version: 2`, `role: source`, `config`, and `once`. The plugin responds with the same version and role and the Source Type as `name`. It then runs the Source and calls the Runtime over the same pipes. Each peer sends one JSON-RPC frame per line. The plugin keeps at most one outstanding call. Protocol 1 Sources and Sinks retain their existing interface.

| Method from plugin | Parameters | Result |
| --- | --- | --- |
| `source.cursor` | `null` | Last committed cursor or `null`. |
| `source.accept` | `record` with an optional `cursor` | `null` after durable acceptance, including an identical replay. An error carries the rejection code in `error.data`. |
| `source.checkpoint` | Cursor JSON value | `null` after the Runtime stores the cursor. |
| `source.report` | Error code string or `null` | `null` after the Runtime updates the Source status. |
| `source.capacity` / `source.pending` | `null` | Boolean capacity or pending-delivery indicator. |
| `source.finished` | `exit` set to `finished` or `stopped`, or an `error` code | Notification without a request ID. |

The Source waits for the `source.accept` response before acknowledging its upstream. The Runtime retains the only delivery ledger and bounds the frame size. On Runtime disconnect, the official executable cancels its active Source. Manifest keys in `input_path_fields` are resolved relative to the Pipeline file and included in input/output path checks. `secret_fields` names configuration fields whose secret references can be passed through to the child environment.

The [Go v2 Source template](../examples/plugins/go_source/) builds as a standalone executable. The [shared protocol check](../scripts/verify-source-protocol.py) exercises it and the official Rust JSONL Source against the same scenarios, then runs each with the CLI and Rust Embedded hosts.
