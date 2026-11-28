#!/usr/bin/env python3
"""Idempotent JSON-RPC Sink using an application-owned SQLite database."""

import json
import os
from pathlib import Path
import sqlite3
import sys


def main():
    os.umask(0o077)
    db = None
    try:
        for line in sys.stdin:
            request = json.loads(line)
            method = request["method"]
            params = request["params"]
            if method == "initialize":
                path = Path(params["config"]["path"])
                path.parent.mkdir(parents=True, exist_ok=True)
                db = sqlite3.connect(path)
                db.execute("PRAGMA synchronous=FULL")
                db.execute(
                    "CREATE TABLE IF NOT EXISTS output (delivery_id TEXT PRIMARY KEY, record_json TEXT)"
                )
                result = {"protocol_version": 1, "role": "sink", "name": "Example sink"}
            elif method == "sink.write":
                with db:
                    db.execute(
                        "INSERT OR IGNORE INTO output VALUES (?, ?)",
                        (params["delivery_id"], json.dumps(params["record"])),
                    )
                result = {"status": "committed"}
            elif method == "shutdown":
                result = {}
            else:
                raise ValueError("Unsupported method")
            print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)
            if method == "shutdown":
                return
    finally:
        if db is not None:
            db.close()


if __name__ == "__main__":
    main()
