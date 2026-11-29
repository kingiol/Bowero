# Bowero Node.js SDK

Start a compatible local runtime using `bowero serve CONFIG --no-start` and set the same control token for your client and server. This package supports Node.js 22 and later.

After the version is available in the public npm registry, install it in an ESM project:

```bash
npm install --save-exact @bowero/sdk@0.1.0
```

```js
import { Client } from "@bowero/sdk";

const client = new Client("http://127.0.0.1:7788", process.env.BOWERO_CONTROL_TOKEN);
await client.start();
const status = await client.status();
console.log(status.pipeline_id, status.phase);
```

Start and stop acknowledge the requested transition. Use status to observe completion.

To connect to a self-hosted gateway, construct `new Client("https://bowero.example.org:8443", serviceToken, { mode: "remote" })`. The default connection mode continues to require loopback HTTP.

Use the records token with `client.records({ cursor, limit })` when the gateway publishes a record feed. Omit the cursor to start from the first available record. Use `page.next_cursor` for the next call and restart from the beginning if the service returns `record_cursor_expired`.
