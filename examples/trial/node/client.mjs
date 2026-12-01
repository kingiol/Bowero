import { Client } from "@bowero/sdk";

const endpoint = process.env.BOWERO_ENDPOINT ?? "http://127.0.0.1:7788";
const token = process.env.BOWERO_CONTROL_TOKEN;
const client = Client.connect(endpoint, token);

await client.start();

const deadline = Date.now() + 20_000;
let delivered = false;
while (Date.now() < deadline) {
  const status = await client.status();
  if (status.sinks.database.delivered >= 3) {
    delivered = true;
    break;
  }
  await new Promise((resolve) => setTimeout(resolve, 100));
}

if (!delivered) {
  throw new Error("timed out waiting for three delivered records");
}

const page = await client.records({ limit: 10 });
for (const record of page.records) {
  console.log(record.id);
}

await client.stop();
