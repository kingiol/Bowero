"""Open an in-process Pipeline or connect to a Standalone Runtime."""

import ipaddress
import json
import math
from http.client import HTTPConnection, HTTPSConnection
from os import PathLike
from typing import Any
from urllib.parse import urlencode, urlsplit

from .embedded import EmbeddedRuntime

__all__ = ["APIError", "Client"]

_MAX_RESPONSE_BYTES = 4 * 1024 * 1024


class APIError(Exception):
    """An unexpected HTTP response from Bowero."""

    def __init__(self, status: int, code: str, message: str):
        super().__init__(message)
        self.status = status
        self.code = code


class Client:
    """Open a Pipeline in-process or connect to a Bowero service."""

    @classmethod
    def connect(cls, endpoint: str, token: str, *, timeout: float = 10.0) -> "Client":
        """Connect to a loopback HTTP endpoint or an HTTPS gateway."""
        mode = "remote" if urlsplit(endpoint).scheme == "https" else "local"
        return cls(endpoint, token, mode=mode, timeout=timeout)

    @staticmethod
    def open(
        *,
        config: str | PathLike[str],
        state_dir: str | PathLike[str],
        records_sink: str | None = None,
    ) -> EmbeddedRuntime:
        """Load a Pipeline in this Python process. Call start() to run it."""
        return EmbeddedRuntime(config, state_dir, records_sink=records_sink)

    def __init__(
        self, endpoint: str, token: str, *, mode: str = "local", timeout: float = 10.0
    ):
        if mode not in ("local", "remote"):
            raise ValueError("Bowero requires a local or remote connection mode")
        if not isinstance(token, str) or not (
            token.isascii() and token.isprintable() and token.strip()
        ):
            raise ValueError("Bowero requires a valid control token")
        if not math.isfinite(timeout) or timeout <= 0:
            raise ValueError("Timeout must be a positive number of seconds")

        if any(char.isspace() or ord(char) < 32 or ord(char) == 127 for char in endpoint):
            raise ValueError("Bowero requires a valid service origin")
        url = urlsplit(endpoint)
        host, port = url.hostname, url.port
        if (
            not host
            or url.username is not None
            or url.path not in ("", "/")
            or any(char in endpoint for char in "?#\\")
        ):
            raise ValueError("Bowero requires a valid service origin")

        if mode == "local":
            try:
                address = ipaddress.ip_address(host)
            except ValueError:
                address = None
            if url.scheme != "http" or address is None or not address.is_loopback:
                raise ValueError("Bowero requires a loopback HTTP endpoint")
        elif url.scheme != "https":
            raise ValueError("Bowero requires an HTTPS service origin")

        self._host = host
        self._port = port
        self._connection_type = HTTPConnection if mode == "local" else HTTPSConnection
        self._token = token
        self._timeout = timeout

    def status(self) -> dict[str, Any]:
        """Read the state of the loaded Pipeline."""
        return self._request("GET", "/v1/status")

    def start(self) -> None:
        """Request that the loaded Pipeline start."""
        self._request("POST", "/v1/pipeline/start")

    def stop(self) -> None:
        """Request that the loaded Pipeline stop."""
        self._request("POST", "/v1/pipeline/stop")

    def records(
        self, *, cursor: str | None = None, limit: int | None = None
    ) -> dict[str, Any]:
        """Read one page from the configured record feed."""
        query: dict[str, str | int] = {}
        if cursor:
            query["cursor"] = cursor
        if limit is not None:
            query["limit"] = limit
        path = "/v1/records"
        if query:
            path += "?" + urlencode(query)
        return self._request("GET", path)

    def _request(self, method: str, path: str) -> dict[str, Any]:
        connection = self._connection_type(self._host, self._port, timeout=self._timeout)
        try:
            connection.request(
                method,
                path,
                headers={"Authorization": "Bearer " + self._token, "Accept": "application/json"},
            )
            with connection.getresponse() as response:
                if method == "POST" and response.status in (200, 202):
                    return {}
                data = response.read(_MAX_RESPONSE_BYTES + 1)
                body = _object_response(data)
                if response.status == 200 and body is not None:
                    return body
                code = body.get("code") if body is not None else None
                message = body.get("message") if body is not None else None
                raise APIError(
                    response.status,
                    code if isinstance(code, str) and code else "invalid_response",
                    message if isinstance(message, str) else "Unexpected response from the runtime",
                )
        finally:
            connection.close()


def _object_response(data: bytes) -> dict[str, Any] | None:
    if len(data) > _MAX_RESPONSE_BYTES:
        return None
    try:
        body = json.loads(data)
    except (ValueError, RecursionError):
        return None
    return body if isinstance(body, dict) else None
