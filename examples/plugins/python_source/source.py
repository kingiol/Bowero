#!/usr/bin/env python3
"""Finite JSON-RPC Source with a replayable cursor."""

import json
import sys


def main():
    records = []
    for line in sys.stdin:
        request = json.loads(line)
        method = request["method"]
        params = request["params"]
        if method == "initialize":
            records = params["config"]["records"]
            result = {"protocol_version": 1, "role": "source", "name": "Example source"}
        elif method == "source.next":
            index = params["cursor"] or 0
            if index == len(records):
                result = {"status": "eof"}
            else:
                result = {
                    "status": "record",
                    "cursor": index + 1,
                    "record": {
                        "external_id": str(index + 1),
                        "kind": "snapshot",
                        "data_type": "example.item.v1",
                        "payload": records[index],
                    },
                }
        elif method == "shutdown":
            result = {}
        else:
            raise ValueError("Unsupported method")
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)
        if method == "shutdown":
            return


if __name__ == "__main__":
    main()
