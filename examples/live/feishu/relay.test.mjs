import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createCipheriv, createHash, randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const root = new URL("../../../", import.meta.url);
const runtimePath = fileURLToPath(new URL("target/debug/bowero", root));
const fixtureKey = "fixture-encryption-key";
const fixtureVerificationToken = "fixture-verification-token";

async function freePort() {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address();
  server.close();
  await once(server, "close");
  return port;
}

function request(port, data, sign = true) {
  const key = createHash("sha256").update(fixtureKey).digest();
  const iv = randomBytes(16);
  const cipher = createCipheriv("aes-256-cbc", key, iv);
  const bytes = Buffer.concat([iv, cipher.update(JSON.stringify(data)), cipher.final()]);
  const body = JSON.stringify({ encrypt: bytes.toString("base64") });
  const headers = { "Content-Type": "application/json" };
  if (sign) {
    const timestamp = String(Math.floor(Date.now() / 1000));
    const nonce = randomBytes(8).toString("hex");
    Object.assign(headers, {
      "X-Lark-Request-Timestamp": timestamp,
      "X-Lark-Request-Nonce": nonce,
      "X-Lark-Signature": sign === "invalid" ? "invalid" :
        createHash("sha256").update(timestamp + nonce + fixtureKey).update(body).digest("hex"),
    });
  }
  return fetch(`http://127.0.0.1:${port}/feishu/events`, {
    method: "POST", headers, body, signal: AbortSignal.timeout(4000),
  });
}

async function waitForPort(port) {
  for (let attempt = 0; attempt < 100; attempt++) {
    try {
      await fetch(`http://127.0.0.1:${port}`, { signal: AbortSignal.timeout(250) });
      return;
    } catch {
      await delay(30);
    }
  }
  assert.fail(`Service on port ${port} did not start`);
}

function stop(process) {
  if (process.exitCode !== null || process.signalCode !== null) return;
  const exited = once(process, "exit");
  process.kill("SIGTERM");
  return exited;
}

test("accepts a signed group event only after Bowero accepts it and deduplicates retries", async (t) => {
  const directory = await mkdtemp(join(tmpdir(), "bowero-feishu-"));
  const webhookPort = await freePort();
  let relayPort = await freePort();
  while (relayPort === webhookPort) relayPort = await freePort();
  const env = {
    ...process.env,
    BOWERO_FEISHU_ENCRYPT_KEY: fixtureKey,
    BOWERO_FEISHU_VERIFICATION_TOKEN: fixtureVerificationToken,
    BOWERO_FEISHU_CHAT_ID: "oc_fixture",
    BOWERO_FEISHU_PORT: String(relayPort),
    BOWERO_FEISHU_WEBHOOK_PORT: String(webhookPort),
    BOWERO_WEBHOOK_TOKEN: "fixture-webhook",
  };
  const children = [];
  t.after(async () => {
    await Promise.all(children.map(stop));
    await rm(directory, { recursive: true, force: true });
  });
  const start = (command, args) => {
    const child = spawn(command, args, { cwd: directory, env, stdio: ["ignore", "ignore", "inherit"] });
    children.push(child);
    return child;
  };
  start(process.execPath, [fileURLToPath(new URL("relay.mjs", import.meta.url))]);
  await waitForPort(relayPort);

  const challenge = await request(relayPort, {
    type: "url_verification", token: fixtureVerificationToken, challenge: "fixture-challenge",
  }, false);
  assert.equal(challenge.status, 200);
  assert.deepEqual(await challenge.json(), { challenge: "fixture-challenge" });

  const payload = {
    schema: "2.0",
    header: { event_id: "fixture-event", event_type: "im.message.receive_v1", token: fixtureVerificationToken },
    event: { message: { chat_type: "group", chat_id: "oc_fixture", message_id: "om_fixture" } },
  };
  assert.equal((await request(relayPort, payload, false)).status, 401);
  assert.equal((await request(relayPort, payload, "invalid")).status, 401);
  assert.equal((await request(relayPort, payload)).status, 503);
  const other = structuredClone(payload);
  other.event.message.chat_id = "oc_other";
  assert.equal((await request(relayPort, other)).status, 200);

  const pipeline = await readFile(new URL("pipeline.yaml", import.meta.url), "utf8");
  await writeFile(join(directory, "pipeline.yaml"), pipeline.replace("7799", String(webhookPort)));
  const startRuntime = () => start(runtimePath, ["run", "pipeline.yaml", "--state-dir", "state"]);
  let runtime = startRuntime();
  await waitForPort(webhookPort);
  assert.equal((await request(relayPort, payload)).status, 200);
  await stop(runtime);
  runtime = startRuntime();
  await waitForPort(webhookPort);
  assert.equal((await request(relayPort, payload)).status, 200);
  await stop(runtime);

  const db = new DatabaseSync(join(directory, "output", "feishu.db"), { readOnly: true });
  try {
    const rows = db.prepare("SELECT record_json FROM records").all();
    assert.equal(rows.length, 1);
    const record = JSON.parse(rows[0].record_json);
    assert.equal(record.data_type, "webhook.event.v1");
    assert.equal(record.source.external_id, "feishu:fixture-event");
    assert.deepEqual(record.payload, {
      platform: "feishu", event_id: "fixture-event", event_type: "im.message.receive_v1",
      message: payload.event.message,
    });
  } finally {
    db.close();
  }
});
