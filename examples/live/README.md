# Real source examples

Run each example with its own local state directory. Resolved relative paths are relative to the Pipeline YAML.

| Example | Setup |
| --- | --- |
| `telegram.yaml` | Set `BOWERO_TELEGRAM_BOT_TOKEN` for a dedicated bot using long polling and send it a test message. |
| `github.yaml` | Replace `owner/repo` with a public repository with issues. Optionally configure a token through `${secret:BOWERO_GITHUB_TOKEN}`. |
| `gmail.yaml` | Follow the local consent workflow below. |
| `webhook.yaml` | Set `BOWERO_WEBHOOK_TOKEN`, then POST JSON to `http://127.0.0.1:7799/events` with a Bearer token and an `Idempotency-Key`. |
| `jetstream.yaml` | Start a JetStream-enabled broker, create stream `BOWERO`, create durable pull consumer `BOWERO_WORKER` with explicit ACK, then publish test messages to a subject in the stream. |

## Gmail authorization

Enable Gmail API in your Google Cloud project, create a Desktop OAuth Client, and add the account as a test user if the consent screen uses Testing mode. Download the client's JSON file and perform consent on a computer with a browser. Store credentials in a protected directory on the runtime machine. [Google Desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app)

```bash
export BOWERO_GMAIL_ACCOUNT=mailbox@example.com
python3 examples/live/gmail_authorize.py /path/to/desktop-client.json \
  "$BOWERO_GMAIL_ACCOUNT" examples/live/gmail.credentials.json
cargo run --locked -p bowero -- run examples/live/gmail.yaml --state-dir .state/gmail
```

The helper uses loopback and PKCE and writes the refresh token to a private file. When the authorization expires, rerun the helper and restart with the same state directory. To use a server, authorize on a desktop, securely transfer the private credential file to the server, and point the Pipeline to that file. [Google refresh token expiration](https://developers.google.com/identity/protocols/oauth2#expiration)

## Gmail restart acceptance

Run the acceptance test in an interactive terminal from the repository root. Use a dedicated test mailbox and credentials created by the helper.

```bash
export BOWERO_GMAIL_CREDENTIALS_FILE="$PWD/examples/live/gmail.credentials.json"
cargo test --locked -p bowero --test live_connectors gmail -- --ignored --exact --nocapture
```

Follow each prompt to send an email with the printed subject. Confirm each message is visible in the test Inbox before pressing Enter. The test keeps the runtime stopped while the second email arrives, then starts it with the previous checkpoint. It checks that the checkpoint advances and both test emails still appear once after a further restart.

Run `official_gmail` instead of `gmail` to switch from built-in to the official plugin after the first email, then switch back. A separate plugin run checks that the same two messages have equal records.
