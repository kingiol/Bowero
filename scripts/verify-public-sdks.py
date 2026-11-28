#!/usr/bin/env python3
"""Install the published SDK versions into clean projects and run one Pipeline with each."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import time
from urllib.error import URLError
from urllib.request import urlopen


ROOT = Path(__file__).resolve().parents[1]
GO_MODULE = "github.com/kingiol/Bowero/sdks/go"

GO_CONSUMER = """package main

import (
    "context"
    "log"
    "os"
    "time"

    bowero "github.com/kingiol/Bowero/sdks/go"
)

func main() {
    ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
    defer cancel()
    client, err := bowero.NewClient(os.Getenv("BOWERO_ENDPOINT"), os.Getenv("BOWERO_CONTROL_TOKEN"))
    if err != nil { log.Fatal(err) }
    if err := client.Start(ctx); err != nil { log.Fatal(err) }
    for ctx.Err() == nil {
        status, err := client.Status(ctx)
        if err != nil { log.Fatal(err) }
        if status.Sinks["database"].Delivered == 3 && status.Sinks["custom_sink"].Delivered == 3 {
            if err := client.Stop(ctx); err != nil { log.Fatal(err) }
            return
        }
        time.Sleep(30*time.Millisecond)
    }
    log.Fatal("delivery timed out")
}
"""

NODE_CONSUMER = """import { setTimeout as delay } from "node:timers/promises";

const { Client } = await import(process.argv[2]);
const client = new Client(process.env.BOWERO_ENDPOINT, process.env.BOWERO_CONTROL_TOKEN);
await client.start();
const deadline = Date.now() + 8000;
while (Date.now() < deadline) {
  const status = await client.status();
  if (status.sinks.database.delivered === 3 && status.sinks.custom_sink.delivered === 3) {
    await client.stop();
    process.exit(0);
  }
  await delay(30);
}
throw new Error("delivery timed out");
"""


def run(args, directory, environment):
    subprocess.run(args, cwd=directory, env=environment, check=True, timeout=180)


@contextmanager
def standalone(runtime, directory):
    fixture = directory / "pipeline"
    shutil.copytree(ROOT / "examples" / "plugins", fixture, ignore=shutil.ignore_patterns("output", "__pycache__"))
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        host, port = reservation.getsockname()
    address = f"{host}:{port}"
    endpoint = f"http://{address}"
    token = secrets.token_hex(24)
    environment = {**os.environ, "BOWERO_ENDPOINT": endpoint, "BOWERO_CONTROL_TOKEN": token}
    with subprocess.Popen(
        [runtime, "serve", "pipeline.yaml", "--no-start", "--listen", address, "--state-dir", "state"],
        cwd=fixture, env=environment, stdin=subprocess.DEVNULL,
    ) as process:
        try:
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError("Standalone exited before its control API became ready")
                try:
                    with urlopen(f"{endpoint}/healthz", timeout=0.3) as response:
                        if response.status == 200:
                            break
                except (URLError, TimeoutError):
                    time.sleep(0.03)
            else:
                raise RuntimeError("Standalone control API failed to become ready")
            yield environment
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()

    for output, table in (("activity.db", "records"), ("plugin.db", "output")):
        path = fixture / "output" / output
        if not path.is_file():
            raise RuntimeError(f"Standalone did not write {output}")
        with sqlite3.connect(path) as db:
            count = db.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
            if count != 3:
                raise RuntimeError(f"Expected three rows in {output}, found {count}")


def verify_go(runtime, root, version):
    project = root / "go-app"
    project.mkdir()
    environment = {
        **os.environ, "GOWORK": "off", "GOPROXY": "https://proxy.golang.org",
        "GOMODCACHE": str(root / "go-modules"), "GOSUMDB": "sum.golang.org",
        "GOPRIVATE": "", "GONOPROXY": "", "GONOSUMDB": "", "GOFLAGS": "",
    }
    run(["go", "mod", "init", "example.com/bowero-public-go"], project, environment)
    run(["go", "get", f"{GO_MODULE}@v{version}"], project, environment)
    (project / "main.go").write_text(GO_CONSUMER)
    with standalone(runtime, project) as control:
        run(["go", "run", "."], project, environment | {
            key: control[key] for key in ("BOWERO_ENDPOINT", "BOWERO_CONTROL_TOKEN")
        })
    print(f"Go SDK v{version}: public install and real Runtime passed", flush=True)


def verify_node(runtime, root, package, version):
    project = root / "node-app"
    project.mkdir()
    user_config = project / "empty.npmrc"
    global_config = project / "global.npmrc"
    user_config.touch()
    global_config.touch()
    (project / "package.json").write_text(json.dumps({"name": "bowero-public-node", "private": True, "type": "module"}))
    environment = {
        key: value for key, value in os.environ.items()
        if not key.upper().startswith("NPM_CONFIG_")
        and key.upper() not in {"NPM_TOKEN", "NODE_AUTH_TOKEN"}
    }
    run([
        "npm", "install", "--save-exact", "--ignore-scripts", "--no-audit",
        "--registry=https://registry.npmjs.org", "--cache", str(root / "npm-cache"),
        "--userconfig", str(user_config), "--globalconfig", str(global_config),
        f"{package}@{version}",
    ], project, environment)
    installed = json.loads((project / "node_modules" / package / "package.json").read_text())
    if installed["version"] != version:
        raise RuntimeError("npm installed an unexpected version")
    (project / "check.mjs").write_text(NODE_CONSUMER)
    with standalone(runtime, project) as environment:
        run(["node", "check.mjs", package], project, environment)
    print(f"{package}@{version}: public install and real Runtime passed", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("npm_package", help="Public registry package name")
    parser.add_argument("--runtime", type=Path, required=True, help="Matching release binary")
    parser.add_argument("--version", default="0.1.0", help="Version without a v prefix")
    args = parser.parse_args()
    if not re.fullmatch(r"(?:@[a-z0-9][a-z0-9_.-]*/)?[a-z0-9][a-z0-9_.-]*", args.npm_package):
        parser.error("invalid npm package name")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", args.version):
        parser.error("invalid release version")
    runtime = args.runtime.resolve(strict=True)
    reported_version = subprocess.check_output([runtime, "--version"], text=True, timeout=5).strip()
    if reported_version != f"bowero {args.version}":
        parser.error(f"expected Runtime bowero {args.version}, got {reported_version}")
    with tempfile.TemporaryDirectory(prefix="bowero-public-sdks-") as directory:
        root = Path(directory)
        verify_go(runtime, root, args.version)
        verify_node(runtime, root, args.npm_package, args.version)


if __name__ == "__main__":
    main()
