"""Run a Bowero Pipeline inside the Python process."""

import json


class EmbeddedError(Exception):
    """A Bowero Runtime error with a machine-readable code."""

    def __init__(self, code, message):
        self.code = code
        super().__init__(message)


class EmbeddedRuntime:
    """Own one in-process Pipeline and its state directory."""

    def __init__(self, config, state_dir, *, records_sink=None):
        try:
            from ._bowero_embedded import NativeRuntime, RuntimeError
        except ModuleNotFoundError as exc:
            if exc.name != "bowero._bowero_embedded":
                raise
            raise ImportError("Install a bowero-sdk wheel for this platform to run Bowero in this process") from exc
        self._native_error = RuntimeError
        self._runtime = self._call(NativeRuntime, config, state_dir, records_sink)

    def _call(self, operation, *args):
        try:
            return operation(*args)
        except self._native_error as exc:
            raise EmbeddedError(*exc.args) from exc

    def start(self, *, once=False):
        self._call(self._runtime.start, once)

    def status(self):
        return json.loads(self._call(self._runtime.status))

    def stop(self):
        self._call(self._runtime.stop)

    def records(self, *, cursor=None, limit=50):
        if type(limit) is not int or not 1 <= limit <= 100:
            raise EmbeddedError("invalid_config", "Record page limit must be an integer from 1 to 100")
        return json.loads(self._call(self._runtime.records, cursor, limit))

    def close(self):
        self._call(self._runtime.close)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
