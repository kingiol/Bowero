#!/usr/bin/env python3
"""Authorize a Google Source using a Google Desktop OAuth Client JSON file."""

import argparse
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import secrets
import sys
import tempfile
import time
from urllib.error import URLError
from urllib.parse import parse_qs, urlencode, urlsplit
from urllib.request import Request, urlopen
import webbrowser


def authorize(client, account, service="gmail"):
    scope = {
        "gmail": "https://www.googleapis.com/auth/gmail.readonly",
        "calendar": "https://www.googleapis.com/auth/calendar.events.readonly",
    }[service]
    state = secrets.token_urlsafe(32)
    verifier = secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    result = {}

    class Callback(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            url = urlsplit(self.path)
            query = parse_qs(url.query)
            if url.path != "/oauth/callback" or query.get("state") != [state]:
                self.send_error(400, "Invalid OAuth response")
                return
            result.update(query)
            self.send_response(200)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.end_headers()
            self.wfile.write(b"Return to the Bowero authorization terminal.")

    with HTTPServer(("127.0.0.1", 0), Callback) as server:
        server.timeout = 1
        redirect = f"http://127.0.0.1:{server.server_port}/oauth/callback"
        query = urlencode({
            "client_id": client["client_id"], "redirect_uri": redirect,
            "response_type": "code", "scope": scope,
            "access_type": "offline", "prompt": "consent", "state": state,
            "code_challenge": challenge, "code_challenge_method": "S256", "login_hint": account,
        })
        url = "https://accounts.google.com/o/oauth2/v2/auth?" + query
        print("Complete consent in the browser. If it did not open, open this URL:")
        print(url, flush=True)
        webbrowser.open(url)
        expires = time.monotonic() + 300
        while not result and time.monotonic() < expires:
            server.handle_request()
    if not result.get("code"):
        raise ValueError("Consent was not completed")

    request = Request("https://oauth2.googleapis.com/token", data=urlencode({
        "client_id": client["client_id"], "client_secret": client["client_secret"],
        "redirect_uri": redirect, "grant_type": "authorization_code",
        "code": result["code"][0], "code_verifier": verifier,
    }).encode())
    with urlopen(request, timeout=20) as response:
        tokens = json.load(response)
    if service == "gmail":
        profile = Request(
            "https://gmail.googleapis.com/gmail/v1/users/me/profile",
            headers={"Authorization": "Bearer " + tokens["access_token"]},
        )
        with urlopen(profile, timeout=20) as response:
            actual_account = json.load(response)["emailAddress"]
        if actual_account.casefold() != account.casefold():
            raise ValueError("The authorized mailbox differs from the requested account")
    return {
        "client_id": client["client_id"],
        "client_secret": client["client_secret"],
        "refresh_token": tokens["refresh_token"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("desktop_client", type=Path)
    parser.add_argument("account")
    parser.add_argument("credentials_file", type=Path)
    parser.add_argument("--service", choices=("gmail", "calendar"), default="gmail")
    args = parser.parse_args()
    try:
        client = json.loads(args.desktop_client.read_text())["installed"]
        credentials = authorize(client, args.account, args.service)
        args.credentials_file.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", dir=args.credentials_file.parent, delete=False) as output:
            json.dump(credentials, output)
            output.flush()
            os.fsync(output.fileno())
        try:
            os.replace(output.name, args.credentials_file)
        finally:
            Path(output.name).unlink(missing_ok=True)
    except (ValueError, KeyError, OSError, URLError):
        print("Google authorization failed. Verify the Desktop OAuth Client, test user, and consent.", file=sys.stderr)
        return 1
    print("Saved local Google credentials with owner-only access.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
