import assert from "node:assert/strict";
import { copyFile, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { setTimeout } from "node:timers/promises";
import { Client } from "@bowero/sdk";
import { EmbeddedRuntime } from "@bowero/sdk/embedded";

test("installed native SDK delivers and reopens a Pipeline", { timeout: 15000 }, async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "bowero-node-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  for (const file of ["pipeline.yaml", "input.jsonl"]) {
    await copyFile(join(process.env.BOWERO_FIXTURES, "offline", file), join(dir, file));
  }
  const open = () => Client.open({
    config: join(dir, "pipeline.yaml"), stateDir: join(dir, "state"), recordsSink: "database",
  });

  const runtime = await open();
  try {
    assert.equal((await runtime.status()).phase, "stopped");
    await assert.rejects(open, { code: "state_locked" });
    await runtime.start({ once: true });
    await waitForDelivery(runtime);
    await runtime.stop();
    const first = await runtime.records({ limit: 1 });
    assert.equal(first.records.length, 1);
    const rest = await runtime.records({ cursor: first.next_cursor });
    assert.deepEqual(
      [...first.records, ...rest.records].map((record) => record.payload.title),
      ["Morning notes", "Open source issue", "Project recap"],
    );
  } finally {
    await runtime.close();
  }
  await runtime.close();
  await assert.rejects(() => runtime.status(), { code: "runtime_closed" });

  const reopened = await EmbeddedRuntime.open(join(dir, "pipeline.yaml"), join(dir, "state"), { recordsSink: "database" });
  try {
    await reopened.start({ once: true });
    await waitForDelivery(reopened);
    assert.equal((await reopened.records()).records.length, 3);
  } finally {
    await reopened.close();
  }
});

async function waitForDelivery(runtime) {
  const deadline = Date.now() + 10000;
  while (Date.now() < deadline) {
    const status = await runtime.status();
    if (status.phase === "stopped" || status.phase === "failed") {
      assert.equal(status.phase, "stopped", JSON.stringify(status));
      assert.equal(status.sinks.database.delivered, 3);
      return;
    }
    await setTimeout(20);
  }
  assert.fail("Pipeline did not finish");
}

test("rejects an addon from a different SDK release", async () => {
  const packageName = `embedded-${process.platform}-${process.arch}`;
  const packageFile = join("node_modules", "@bowero", packageName, "package.json");
  const original = await readFile(packageFile, "utf8");
  const metadata = JSON.parse(original);
  try {
    await writeFile(packageFile, JSON.stringify({ ...metadata, version: "0.0.0" }));
    const runner = spawnSync(process.execPath, ["--input-type=module", "-e", `
      import assert from "node:assert/strict";
      import { Client } from "@bowero/sdk";
      await assert.rejects(() => Client.open({ config: "unused", stateDir: "unused" }), {
        code: "runtime_version_mismatch"
      });
    `], { encoding: "utf8" });
    assert.equal(runner.status, 0, runner.stderr);
  } finally {
    await writeFile(packageFile, original);
  }
});
