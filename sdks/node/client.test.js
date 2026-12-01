import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, chmodSync, mkdirSync, mkdtempSync, rmSync, statSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { APIError, Client } from "./index.js";

test("validates the local endpoint and token", () => {
  assert.throws(() => new Client("https://example.org", "token"), TypeError);
  assert.throws(() => new Client("http://127.0.0.1:1234", ""), TypeError);
});

test("requires an explicit HTTPS origin in remote mode", () => {
  const remote = { mode: "remote" };
  assert.doesNotThrow(() => new Client("https://example.org", "token", remote));
  assert.throws(() => new Client("http://127.0.0.1:1234", "token", remote), TypeError);
  assert.throws(() => new Client("https://example.org/path", "token", remote), TypeError);
});

test("connect accepts loopback HTTP and HTTPS origins", () => {
  assert.ok(Client.connect("http://127.0.0.1:1234", "token") instanceof Client);
  assert.ok(Client.connect("https://example.org", "token") instanceof Client);
  assert.throws(() => Client.connect("http://example.org", "token"), TypeError);
});

test("controls the standalone runtime and runs external plugins", {
  skip: !process.env.BOWERO_BIN, timeout: 20_000,
}, async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "bowero-node-"));
  const listener = net.createServer();
  listener.listen(0, "127.0.0.1");
  await once(listener, "listening");
  const endpoint = "127.0.0.1:" + listener.address().port;
  await new Promise((resolve, reject) => listener.close((error) => error ? reject(error) : resolve()));
  const files = [
    "pipeline.yaml", "python_source/plugin.yaml", "python_source/source.py",
    "python_sink/plugin.yaml", "python_sink/sink.py",
  ];
  for (const file of files) {
    const dest = join(dir, file);
    mkdirSync(dirname(dest), { recursive: true });
    copyFileSync(new URL("../../examples/plugins/" + file, import.meta.url), dest);
    if (file.endsWith(".py")) chmodSync(dest, 0o700);
  }
  const token = "node-integration-token";
  const child = spawn(process.env.BOWERO_BIN, [
    "serve", "pipeline.yaml", "--listen", endpoint, "--no-start", "--state-dir", "state", "--records-sink", "database",
  ], { cwd: dir, env: { ...process.env, BOWERO_CONTROL_TOKEN: token }, stdio: ["ignore", "ignore", "inherit"] });
  const exited = once(child, "exit");
  t.after(async () => {
    child.kill("SIGINT");
    const stopTimer = setTimeout(() => child.kill("SIGKILL"), 12_000);
    try { await exited; } finally { clearTimeout(stopTimer); rmSync(dir, { recursive: true, force: true }); }
  });

  const client = Client.connect("http://" + endpoint, token);
  async function waitFor(predicate) {
    const deadline = Date.now() + 5_000;
    while (Date.now() < deadline) {
      const status = await client.status({ timeoutMs: 400 }).catch(() => null);
      if (status && predicate(status)) return;
      await delay(25);
    }
    assert.fail("timed out waiting for pipeline status");
  }
  await waitFor((status) => status.phase === "stopped");
  const invalid = new Client("http://" + endpoint, "incorrect-token");
  await assert.rejects(invalid.status(), (error) =>
    error instanceof APIError && error.status === 401 && error.code === "unauthorized");
  for (let repeat = 0; repeat < 2; repeat++) {
    await client.start();
    await waitFor((status) =>
      status.sinks.database.delivered === 3 && status.sinks.custom_sink.delivered === 3);
    await client.start();
    await client.stop();
    await waitFor((status) => status.phase === "stopped");
  }
  await client.stop();
  const first = await client.records({ limit: 1 });
  assert.equal(first.records.length, 1);
  assert.ok(first.next_cursor);
  const remainder = await client.records({ cursor: first.next_cursor });
  assert.equal(remainder.records.length, 2);
  assert.notEqual(remainder.records[0].id, first.records[0].id);
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(client.status({ signal: controller.signal }), { name: "AbortError" });
  for (const [file, table] of [["activity.db", "records"], ["plugin.db", "output"]]) {
    const database = join(dir, "output", file);
    assert.ok(statSync(database).isFile());
    const count = execFileSync("sqlite3", [database, "SELECT count(*) FROM " + table],
      { encoding: "utf8" });
    assert.equal(count.trim(), "3");
  }
});
