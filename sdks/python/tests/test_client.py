import json
import os
from pathlib import Path
import selectors
import shutil
import subprocess
import tempfile
import time
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread

from bowero import APIError, Client


class ClientTests(unittest.TestCase):
    def test_validates_service_origin_and_token(self):
        for endpoint in (
            "http://localhost", "http://192.0.2.1", "https://127.0.0.1",
            "http://127.0.0.1/path", "http://127.0.0.1?",
            "http://user@127.0.0.1", "http://127.0.0.1:65536",
        ):
            with self.subTest(endpoint=endpoint), self.assertRaises(ValueError):
                Client(endpoint, "token")
        for token in ("", " ", "token\r\nInjected: value"):
            with self.subTest(token=token), self.assertRaises(ValueError):
                Client("http://127.0.0.1", token)
        Client("http://[::1]:7788/", "token")
        Client("https://example.org:8443", "token", mode="remote")
        with self.assertRaises(ValueError):
            Client("http://127.0.0.1", "token", mode="remote")

    def test_connect_accepts_loopback_http_and_https(self):
        self.assertIsInstance(Client.connect("http://127.0.0.1", "token"), Client)
        self.assertIsInstance(Client.connect("https://example.org", "token"), Client)
        with self.assertRaises(ValueError):
            Client.connect("http://example.org", "token")

    def test_encodes_pagination_and_does_not_follow_redirects(self):
        requests = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                requests.append((self.path, self.headers.get("Authorization")))
                if self.path.startswith("/v1/records?"):
                    self.send_response(200)
                    self.end_headers()
                    self.wfile.write(b'{"records":[],"next_cursor":null}')
                else:
                    self.send_response(302)
                    self.send_header("Location", "/unexpected")
                    self.end_headers()

            def log_message(self, *args):
                pass

        with HTTPServer(("127.0.0.1", 0), Handler) as server:
            worker = Thread(target=server.serve_forever)
            worker.start()
            try:
                client = Client(f"http://127.0.0.1:{server.server_port}", "test-token")
                self.assertEqual(client.records(cursor="a+b&=", limit=1)["records"], [])
                with self.assertRaises(APIError) as error:
                    client.status()
                self.assertEqual((error.exception.status, error.exception.code), (302, "invalid_response"))
            finally:
                server.shutdown()
                worker.join()

        self.assertEqual(requests, [
            ("/v1/records?cursor=a%2Bb%26%3D&limit=1", "Bearer test-token"),
            ("/v1/status", "Bearer test-token"),
        ])

    @unittest.skipUnless(os.environ.get("BOWERO_BIN"), "Set BOWERO_BIN to test the Runtime")
    def test_controls_runtime_and_reads_all_records(self):
        fixture = Path(__file__).resolve().parents[3] / "examples" / "offline"
        token = "python-integration-token"
        with tempfile.TemporaryDirectory() as directory:
            for name in ("pipeline.yaml", "input.jsonl"):
                shutil.copyfile(fixture / name, Path(directory) / name)
            with subprocess.Popen(
                [
                    str(Path(os.environ["BOWERO_BIN"]).resolve()), "serve", "pipeline.yaml",
                    "--listen", "127.0.0.1:0", "--supervised", "--no-start",
                    "--state-dir", "state", "--records-sink", "database",
                ],
                cwd=directory,
                env={**os.environ, "BOWERO_CONTROL_TOKEN": token},
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
            ) as runtime:
                try:
                    with selectors.DefaultSelector() as selector:
                        selector.register(runtime.stdout, selectors.EVENT_READ)
                        self.assertTrue(selector.select(10), "Runtime did not report readiness")
                    ready = json.loads(runtime.stdout.readline())
                    self.assertEqual(ready["event"], "ready")
                    endpoint = "http://" + ready["address"]

                    client = Client.connect(endpoint, token, timeout=2)
                    self.assertEqual(client.status()["pipeline_id"], "activity")
                    self.assertEqual(client.status()["phase"], "stopped")
                    with self.assertRaises(APIError) as error:
                        Client(endpoint, "incorrect-token").status()
                    self.assertEqual((error.exception.status, error.exception.code), (401, "unauthorized"))

                    client.start()
                    self.wait_for(client, lambda status: status["sinks"]["database"]["delivered"] == 3)
                    client.stop()
                    self.wait_for(client, lambda status: status["phase"] == "stopped")

                    first_page = client.records(limit=1)
                    self.assertEqual(len(first_page["records"]), 1)
                    self.assertTrue(first_page["next_cursor"])
                    remainder = client.records(cursor=first_page["next_cursor"])
                    self.assertEqual(len(remainder["records"]), 2)
                    records = first_page["records"] + remainder["records"]
                    self.assertEqual(len({record["id"] for record in records}), 3)
                    self.assertEqual({record["source"]["instance_id"] for record in records}, {"local_fixture"})
                finally:
                    runtime.stdin.close()
                    try:
                        runtime.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        runtime.kill()
                        raise

    def wait_for(self, client, predicate):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            status = client.status()
            if predicate(status):
                return
            time.sleep(0.025)
        self.fail(f"Unexpected final Pipeline status: {status}")
