#!/usr/bin/env python3
"""Install versioned SDKs into clean projects and run one Pipeline with each."""

import argparse
from contextlib import contextmanager
import hashlib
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
GO_REPOSITORY = "https://github.com/kingiol/Bowero"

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
    client, err := bowero.Connect(os.Getenv("BOWERO_ENDPOINT"), os.Getenv("BOWERO_CONTROL_TOKEN"))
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
const client = Client.connect(process.env.BOWERO_ENDPOINT, process.env.BOWERO_CONTROL_TOKEN);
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
def standalone(runtime, directory, source):
    fixture = directory / "pipeline"
    shutil.copytree(source / "examples" / "plugins", fixture, ignore=shutil.ignore_patterns("output", "__pycache__"))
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

    expected = [
        ("1", {"title": "Morning notes"}),
        ("2", {"title": "Open source issue"}),
        ("3", {"title": "Project recap"}),
    ]
    delivered = []
    for output, table in (("activity.db", "records"), ("plugin.db", "output")):
        path = fixture / "output" / output
        if not path.is_file():
            raise RuntimeError(f"Standalone did not write {output}")
        with sqlite3.connect(path) as db:
            records = [json.loads(row[0]) for row in db.execute(f"SELECT record_json FROM {table}")]
        records.sort(key=lambda record: record["source"]["external_id"])
        if [(record["source"]["external_id"], record["payload"]) for record in records] != expected:
            raise RuntimeError(f"{output} did not contain the three expected records")
        delivered.append(records)
    if delivered[0] != delivered[1]:
        raise RuntimeError("SQLite and the external Sink delivered different records")


def go_environment(cache, proxy="https://proxy.golang.org", sum_db="sum.golang.org"):
    return {
        **os.environ, "GOENV": "off", "GOTOOLCHAIN": "local", "GOWORK": "off",
        "GOPROXY": proxy, "GOMODCACHE": str(cache), "GOSUMDB": sum_db,
        "GOPRIVATE": "", "GONOPROXY": "", "GONOSUMDB": "", "GOFLAGS": "",
    }


def verify_go(runtime, root, version, source, candidate_proxy=None):
    project = root / "go-app"
    project.mkdir()
    cache = root / "go-modules"
    environment = go_environment(cache)
    if candidate_proxy:
        environment.update(GOPROXY=candidate_proxy, GOSUMDB="off")
    run(["go", "mod", "init", "example.com/bowero-public-go"], project, environment)
    run(["go", "get", f"{GO_MODULE}@v{version}"], project, environment)
    installed = json.loads(subprocess.check_output(
        ["go", "list", "-m", "-json", GO_MODULE], cwd=project, env=environment, text=True, timeout=60,
    ))
    if installed["Version"] != f"v{version}" or "Replace" in installed:
        raise RuntimeError("Go installed an unexpected module version or replacement")
    if not (Path(installed["Dir"]) / "LICENSE").is_file():
        raise RuntimeError("Go module did not include its license")
    (project / "main.go").write_text(GO_CONSUMER)
    with standalone(runtime, project, source) as control:
        run(["go", "run", "."], project, environment | {
            key: control[key] for key in ("BOWERO_ENDPOINT", "BOWERO_CONTROL_TOKEN")
        })
    print(f"Go SDK v{version}: versioned install and real Runtime passed", flush=True)


def npm_settings(root):
    user_config = root / "empty.npmrc"
    global_config = root / "global.npmrc"
    user_config.touch()
    global_config.touch()
    environment = {
        key: value for key, value in os.environ.items()
        if not key.upper().startswith("NPM_CONFIG_")
        and key.upper() not in {"NPM_TOKEN", "NODE_AUTH_TOKEN"}
    }
    options = [
        "--ignore-scripts", "--registry=https://registry.npmjs.org", "--cache", str(root / "npm-cache"),
        "--userconfig", str(user_config), "--globalconfig", str(global_config),
    ]
    return options, environment


def verify_node(runtime, root, package, version, source, candidate_tarball=None):
    project = root / "node-app"
    project.mkdir()
    (project / "package.json").write_text(json.dumps({"name": "bowero-public-node", "private": True, "type": "module"}))
    options, environment = npm_settings(root)
    spec = f"{package}@{version}"
    if candidate_tarball:
        options.append("--offline")
        spec = str(candidate_tarball)
    run(["npm", "install", "--save-exact", "--no-audit", *options, spec], project, environment)
    installed_path = project / "node_modules" / package
    installed = json.loads((installed_path / "package.json").read_text())
    if installed["name"] != package or installed["version"] != version:
        raise RuntimeError("npm installed an unexpected package or version")
    for required in ("LICENSE", installed["exports"]["."]["types"]):
        if not (installed_path / required).is_file():
            raise RuntimeError(f"npm package is missing {required}")
    (project / "check.mjs").write_text(NODE_CONSUMER)
    with standalone(runtime, project, source) as environment:
        run(["node", "check.mjs", package], project, environment)
    print(f"{package}@{version}: versioned install and real Runtime passed", flush=True)


def candidate_artifacts(root, revision, package, version):
    commit = subprocess.check_output(
        ["git", "rev-parse", "--verify", "--end-of-options", f"{revision}^{{commit}}"],
        cwd=ROOT, text=True, timeout=5,
    ).strip()
    source = root / "release-source"
    source.mkdir()
    run(["git", "init", "--quiet"], source, os.environ)
    run(["git", "fetch", "--quiet", "--depth=1", "--no-tags", str(ROOT), commit], source, os.environ)
    run(["git", "checkout", "--quiet", "--detach", commit], source, os.environ)
    run(["git", "-c", "tag.gpgSign=false", "tag", f"sdks/go/v{version}", commit], source, os.environ)

    producer = root / "go-artifacts"
    producer.mkdir()
    cache = root / "go-vcs-cache"
    environment = go_environment(cache, "direct", "off")
    environment.update({
        "GIT_ALLOW_PROTOCOL": "file", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_COUNT": "1",
        "GIT_CONFIG_KEY_0": f"url.{source.as_uri()}/.insteadOf", "GIT_CONFIG_VALUE_0": GO_REPOSITORY,
    })
    run(["go", "mod", "init", "example.com/bowero-go-artifacts"], producer, environment)
    run(["go", "mod", "download", f"{GO_MODULE}@v{version}"], producer, environment)

    node_source = source / "sdks" / "node"
    options, environment = npm_settings(root)
    artifact = json.loads(subprocess.check_output(
        ["npm", "pack", "--json", "--offline", "--pack-destination", str(root), *options],
        cwd=node_source, env=environment, text=True, timeout=180,
    ))[0]
    if artifact["name"] != package or artifact["version"] != version:
        raise RuntimeError("Candidate npm name or version differs from the requested release")
    print(f"Isolated candidate from {commit}", flush=True)
    return source, (cache / "cache" / "download").as_uri(), root / artifact["filename"]


def save_npm_candidate(tarball, directory):
    directory.mkdir(parents=True, exist_ok=True)
    checksum = f"{tarball.name}.sha256"
    with tempfile.TemporaryDirectory(prefix=".npm-candidate-", dir=directory) as staging:
        staged = Path(staging) / tarball.name
        shutil.copyfile(tarball, staged)
        digest = hashlib.sha256(staged.read_bytes()).hexdigest()
        (staged.parent / checksum).write_text(f"{digest}  {tarball.name}\n", encoding="ascii")
        staged.replace(directory / tarball.name)
        (staged.parent / checksum).replace(directory / checksum)
    print(f"Verified npm candidate: {directory / tarball.name}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("npm_package", help="Expected npm package name")
    parser.add_argument("--runtime", type=Path, required=True, help="Matching release binary")
    parser.add_argument("--version", default="0.1.0", help="Version without a v prefix")
    parser.add_argument("--candidate-ref", help="Build local artifacts from this Git commit or ref")
    parser.add_argument("--npm-dist-dir", type=Path, help="Save the verified npm candidate and checksum")
    args = parser.parse_args()
    if not re.fullmatch(r"(?:@[a-z0-9][a-z0-9_.-]*/)?[a-z0-9][a-z0-9_.-]*", args.npm_package):
        parser.error("invalid npm package name")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", args.version):
        parser.error("invalid release version")
    if args.npm_dist_dir and not args.candidate_ref:
        parser.error("--npm-dist-dir requires --candidate-ref")
    runtime = args.runtime.resolve(strict=True)
    reported_version = subprocess.check_output([runtime, "--version"], text=True, timeout=5).strip()
    if reported_version != f"bowero {args.version}":
        parser.error(f"expected Runtime bowero {args.version}, got {reported_version}")
    with tempfile.TemporaryDirectory(prefix="bowero-sdk-install-") as directory:
        root = Path(directory).resolve()
        source, proxy, tarball = ROOT, None, None
        if args.candidate_ref:
            source, proxy, tarball = candidate_artifacts(root, args.candidate_ref, args.npm_package, args.version)
        verify_go(runtime, root, args.version, source, proxy)
        verify_node(runtime, root, args.npm_package, args.version, source, tarball)
        if args.npm_dist_dir:
            save_npm_candidate(tarball, args.npm_dist_dir)


if __name__ == "__main__":
    main()
