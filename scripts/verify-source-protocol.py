#!/usr/bin/env python3
"""Exercise the v2 Source contract against Go and Rust executables."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
from queue import Queue
import shutil
import sqlite3
import subprocess
import tempfile
from threading import Thread


ROOT = Path(__file__).resolve().parents[1]
PAYLOADS = [
    {"title": "Morning notes"},
    {"title": "Open source issue"},
    {"title": "Project recap"},
]
TIMEOUT = 15


class Source:
    def __init__(self, command):
        self.process = subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        self.out = Queue()

        def read_output():
            for line in self.process.stdout:
                self.out.put(line)
            self.out.put(None)

        self.reader = Thread(target=read_output, daemon=True)
        self.reader.start()

    def send(self, **fields):
        print(json.dumps({"jsonrpc": "2.0", **fields}), file=self.process.stdin, flush=True)

    def receive(self):
        line = self.out.get(timeout=TIMEOUT)
        assert line is not None, "Source exited before sending the expected frame"
        frame = json.loads(line)
        assert frame.pop("jsonrpc") == "2.0", frame
        return frame

    def request(self, method):
        frame = self.receive()
        assert frame["method"] == method and isinstance(frame["id"], int), frame
        return frame

    def reply(self, request, result=None, error=None):
        if error:
            self.send(id=request["id"], error={"code": -32000, "message": error, "data": error})
        else:
            self.send(id=request["id"], result=result)

    def start(self, name, config, cursor=None, once=True):
        self.send(id=1, method="initialize", params={
            "protocol_version": 2, "role": "source", "config": config, "once": once,
        })
        assert self.receive() == {
            "id": 1, "result": {"protocol_version": 2, "role": "source", "name": name},
        }
        self.reply(self.request("source.cursor"), cursor)

    def disconnect(self):
        self.process.stdin.close()
        self.process.wait(timeout=TIMEOUT)
        self.reader.join(timeout=TIMEOUT)


@contextmanager
def source_process(command):
    source = Source(command)
    try:
        yield source
    finally:
        if source.process.poll() is None:
            source.process.kill()
        source.process.wait()
        source.reader.join(timeout=TIMEOUT)
        source.process.stdin.close()
        source.process.stdout.close()


def verify_protocol(command, name, config):
    with source_process(command) as source:
        source.send(id=1, method="initialize", params={
            "protocol_version": 1, "role": "source", "config": config, "once": True,
        })
        source.disconnect()
        assert source.process.returncode != 0, "Source accepted an incompatible protocol"
        assert source.out.get(timeout=TIMEOUT) is None

    with source_process(command) as source:
        source.send(id=1, method="initialize", params={
            "protocol_version": 2, "role": "source", "config": config, "once": True,
        })
        source.receive()
        source.request("source.cursor")
        print("{", file=source.process.stdin, flush=True)
        source.disconnect()
        for line in iter(lambda: source.out.get(timeout=TIMEOUT), None):
            frame = json.loads(line)
            assert frame["method"] == "source.finished" and "error" in frame["params"], frame

    # Disconnect with the first record in flight, before the host commits it.
    with source_process(command) as source:
        source.start(name, config)
        first = source.request("source.accept")["params"]
        assert first["record"]["payload"] == PAYLOADS[0]
        source.disconnect()

    # Replay exactly the same record, then disconnect after commit without an ACK.
    with source_process(command) as source:
        source.start(name, config)
        replay = source.request("source.accept")
        assert replay["params"] == first, replay
        source.reply(replay, error="capacity_reached")
        source.reply(source.request("source.pending"), True)
        retry = source.request("source.accept")
        assert retry["params"] == first, retry
        source.disconnect()

    with source_process(command) as source:
        source.start(name, config, cursor=first["cursor"])
        for payload in PAYLOADS[1:]:
            submission = source.request("source.accept")
            assert submission["params"]["record"]["payload"] == payload, submission
            assert submission["params"]["record"]["external_id"] != first["record"]["external_id"]
            source.reply(submission)
        assert source.receive() == {"method": "source.finished", "params": {"exit": "finished"}}
        assert source.process.wait(timeout=TIMEOUT) == 0

    with source_process(command) as source:
        source.start(name, config)
        source.reply(source.request("source.accept"), error="capacity_reached")
        source.reply(source.request("source.pending"), False)
        assert source.receive() == {"method": "source.finished", "params": {"error": "delivery_failed"}}
        assert source.process.wait(timeout=TIMEOUT) == 0

    with source_process(command) as source:
        source.start(name, config, once=False)
        source.reply(source.request("source.accept"), error="capacity_reached")
        source.disconnect()


def verify_runtime(directory, pipeline, instance, cli, embedded):
    def run(host, state):
        subprocess.run(
            [*host, pipeline, "--once", "--state-dir", state],
            cwd=directory, check=True, timeout=TIMEOUT,
        )

    run([cli, "run"], "state")
    run([embedded], "state")
    state_path = directory / "state/runtime.db"
    with sqlite3.connect(state_path) as state:
        cursor = state.execute("SELECT cursor FROM sources WHERE id = ?", (instance,)).fetchone()
        assert json.loads(cursor[0])["line"] == len(PAYLOADS)
        # Force the same inputs through durable acceptance and test ledger deduplication.
        state.execute("UPDATE sources SET cursor = NULL WHERE id = ?", (instance,))
    run([cli, "run"], "state")
    with sqlite3.connect(state_path) as state:
        assert state.execute("SELECT count(*) FROM records").fetchone() == (len(PAYLOADS),)
        assert state.execute("SELECT count(*) FROM deliveries WHERE status = 'delivered'").fetchone() == (2 * len(PAYLOADS),)
        assert state.execute("SELECT cursor FROM sources WHERE id = ?", (instance,)).fetchone() == cursor
    with sqlite3.connect(directory / "output/activity.db") as sink:
        records = [json.loads(row[0]) for row in sink.execute("SELECT record_json FROM records")]
    archive = [json.loads(line) for line in (directory / "output/activity.jsonl").read_text().splitlines()]
    ordered = lambda items: sorted(items, key=lambda item: item["id"])
    assert ordered(records) == ordered(archive)
    assert sorted(record["payload"]["title"] for record in records) == sorted(
        payload["title"] for payload in PAYLOADS
    )
    assert all(record["source"]["instance_id"] == instance for record in records)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime", type=Path)
    parser.add_argument("embedded", type=Path)
    parser.add_argument("official_plugin", type=Path)
    parser.add_argument("--go-template", type=Path, default=ROOT / "examples/plugins/go_source")
    args = parser.parse_args()
    cli, embedded = args.runtime.resolve(), args.embedded.resolve()

    with tempfile.TemporaryDirectory(prefix="bowero-source-protocol-") as temporary:
        directory = Path(temporary)
        go = directory / "golang"
        go.mkdir()
        for filename in ("go.mod", "main.go", "plugin.yaml", "pipeline.yaml"):
            shutil.copyfile(args.go_template / filename, go / filename)
        binary = go / "bowero-go-source"
        subprocess.run(
            ["go", "build", "-o", binary, "."], cwd=go, check=True, timeout=120,
            env={**os.environ, "GOPROXY": "off", "GOWORK": "off", "GOTOOLCHAIN": "local"},
        )
        verify_protocol([binary], "example.go.source", {"records": PAYLOADS})
        verify_runtime(go, "pipeline.yaml", "custom_source", cli, embedded)
        print("Go v2 Source passed protocol, CLI and Embedded checks")

        rust = directory / "rust"
        shutil.copytree(ROOT / "examples/official/local_jsonl", rust, ignore=shutil.ignore_patterns("output", "state"))
        binary = rust / "bowero-source-plugin"
        shutil.copy2(args.official_plugin.resolve(), binary)
        sample = rust / "input.jsonl"
        sample.write_text("".join(json.dumps(payload) + "\n" for payload in PAYLOADS))
        verify_protocol([binary, "local_jsonl"], "local_jsonl", {"path": str(sample)})
        verify_runtime(rust, "pipeline.yaml", "local_fixture", cli, embedded)
        print("Rust v2 Source passed the same protocol, CLI and Embedded checks")


if __name__ == "__main__":
    main()
