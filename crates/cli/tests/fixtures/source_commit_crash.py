#!/usr/bin/env python3
"""Disconnect a Source once before submission and once after the durable reply."""

import json
from pathlib import Path
from select import select
import subprocess
import sys


def forward(stream, frame):
    stream.write(frame)
    stream.flush()


def main():
    before = Path("before-submission")
    after = Path("after-commit")
    with subprocess.Popen(sys.argv[1:], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0) as source:
        forward(source.stdin, sys.stdin.buffer.readline())
        try:
            while True:
                ready, _, _ = select([sys.stdin.buffer, source.stdout], [], [])
                if sys.stdin.buffer in ready:
                    return 1
                frame = source.stdout.readline()
                if not frame:
                    return 0
                packet = json.loads(frame)
                is_submission = packet.get("method") == "source.accept"
                if is_submission and not before.exists():
                    before.touch()
                    return 1
                forward(sys.stdout.buffer, frame)
                if "method" not in packet or "id" not in packet:
                    continue
                response = sys.stdin.buffer.readline()
                if not response:
                    return 1
                if is_submission and not after.exists() and "result" in json.loads(response):
                    after.touch()
                    return 1
                forward(source.stdin, response)
        finally:
            if source.poll() is None:
                source.kill()


if __name__ == "__main__":
    raise SystemExit(main())
