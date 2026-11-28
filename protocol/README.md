# M1 protocol fixtures

The public contracts are described in the [runtime specification](../docs/runtime-spec.md). The SDK control API is HTTP/JSON under `/v1/`. Plugin protocol version 1 is JSON-RPC 2.0 carried over stdin/stdout, one request and response per line. Plugin applications use stderr for diagnostics and reserve stdout for the protocol.

See the [Python Source](../examples/plugins/python_source/) and [Python Sink](../examples/plugins/python_sink/) for runnable implementations and [control-status.json](control-status.json) for the SDK status envelope.
