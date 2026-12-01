# Bowero Node.js SDK

Use `Client.open()` to load a Pipeline in-process or `Client.connect()` to use a running service. For local HTTP, start a compatible runtime using `bowero serve CONFIG --no-start` and set the same control token for your client and server. This package supports Node.js 22 and later.

After the version is available in the public npm registry, install the SDK in an ESM project. npm selects the matching optional native dependency on macOS arm64 or Linux x64 with glibc:

```bash
npm install --save-exact @bowero/sdk@0.1.0
```

```js
import { Client } from "@bowero/sdk";

const client = Client.connect("http://127.0.0.1:7788", process.env.BOWERO_CONTROL_TOKEN);
await client.start();
const status = await client.status();
console.log(status.pipeline_id, status.phase);
```

Start and stop acknowledge the requested transition. Use status to observe completion.

For a self-hosted gateway, use `Client.connect("https://bowero.example.org:8443", serviceToken)`. A plain HTTP endpoint must be loopback.

Use the records token with `client.records({ cursor, limit })` when the gateway publishes a record feed. Omit the cursor to start from the first available record. Use `page.next_cursor` for the next call and restart from the beginning if the service returns `record_cursor_expired`.

## Embedded Runtime

`Client.open()` loads a Pipeline in the current process. Call `start()` to begin execution. If optional dependencies were omitted or the platform has no addon, the HTTP client remains available.

```js
import { Client } from "@bowero/sdk";

const runtime = await Client.open({
  config: "pipeline.yaml",
  stateDir: "state",
  recordsSink: "database",
});
try {
  await runtime.start();
  console.log(await runtime.status());
} finally {
  await runtime.close();
}
```

Use `records()` for committed records from the selected SQLite Sink. `stop()` requests a Pipeline stop and `close()` waits for shutdown and releases the state directory. External plugins still run as child processes. The HTTP client at `@bowero/sdk` continues to connect to a separately deployed Runtime.
