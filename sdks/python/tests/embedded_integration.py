import os
from pathlib import Path
from shutil import copytree, ignore_patterns
from tempfile import TemporaryDirectory
from time import monotonic, sleep
import unittest

from bowero import Client
from bowero.embedded import EmbeddedError, EmbeddedRuntime


class EmbeddedRuntimeTest(unittest.TestCase):
    def test_finite_pipeline_and_reopen(self):
        with TemporaryDirectory() as directory:
            workspace = Path(directory)
            config = self.copy_fixture(workspace, "offline")
            state = workspace / "state"

            with Client.open(config=config, state_dir=state, records_sink="database") as runtime:
                self.assertEqual(runtime.status()["phase"], "stopped")
                with self.assertRaises(EmbeddedError) as locked:
                    Client.open(config=config, state_dir=state)
                self.assertEqual(locked.exception.code, "state_locked")
                runtime.start()
                self.wait_for_status(runtime, "running", delivered=3)
                runtime.stop()
                self.wait_for_status(runtime, "stopped", delivered=3)
                page = runtime.records(limit=1)
                self.assertEqual(len(page["records"]), 1)
                rest = runtime.records(cursor=page["next_cursor"])
                titles = [record["payload"]["title"] for record in page["records"] + rest["records"]]
                self.assertEqual(titles, ["Morning notes", "Open source issue", "Project recap"])

            runtime.close()
            with self.assertRaises(EmbeddedError) as closed:
                runtime.status()
            self.assertEqual(closed.exception.code, "runtime_closed")

            with Client.open(config=config, state_dir=state, records_sink="database") as reopened:
                reopened.start(once=True)
                self.wait_for_status(reopened, "stopped", delivered=3)
                self.assertEqual(len(reopened.records()["records"]), 3)

    def test_external_plugin(self):
        with TemporaryDirectory() as directory:
            workspace = Path(directory)
            config = self.copy_fixture(workspace, "plugins")
            with EmbeddedRuntime(config, workspace / "state", records_sink="database") as runtime:
                runtime.start(once=True)
                self.wait_for_status(runtime, "stopped", delivered=3)
                self.assertEqual(len(runtime.records()["records"]), 3)

    def copy_fixture(self, workspace, name):
        source = Path(os.environ["BOWERO_FIXTURES"]) / name
        return copytree(
            source, workspace / "fixture", ignore=ignore_patterns("output", "__pycache__")
        ) / "pipeline.yaml"

    def wait_for_status(self, runtime, phase, *, delivered):
        deadline = monotonic() + 10
        while monotonic() < deadline:
            status = runtime.status()
            self.assertNotEqual(status["phase"], "failed", status)
            if status["phase"] == phase and status["sinks"]["database"]["delivered"] == delivered:
                return
            sleep(0.02)
        self.fail("Pipeline did not finish")


if __name__ == "__main__":
    unittest.main()
