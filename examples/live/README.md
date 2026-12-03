# Real source examples

Run each example with its own local state directory. Resolved relative paths are relative to the Pipeline YAML. [Source 接入与待验证清单](../../docs/guides/source-onboarding.md)

| Example | Setup |
| --- | --- |
| `telegram.yaml` | Create a dedicated long-polling bot and save its token locally. [Telegram Bot setup](../official/telegram_bot/README.md) |
| `github.yaml` | Replace `owner/repo` with a public repository with issues. Optionally configure a token through `${secret:BOWERO_GITHUB_TOKEN}`. |
| `gmail.yaml` | Follow the local consent workflow below. |
| Google Calendar | [Authorize and run the official Source Plugin](../official/google_calendar/README.md). |
| `feishu/pipeline.yaml` | [Forward encrypted events from one authorized Feishu group](feishu/README.md). |
| `webhook.yaml` | Set `BOWERO_WEBHOOK_TOKEN`, then POST JSON to `http://127.0.0.1:7799/events` with a Bearer token and an `Idempotency-Key`. |
| `jetstream.yaml` | Start a JetStream-enabled broker, create stream `BOWERO`, create durable pull consumer `BOWERO_WORKER` with explicit ACK, then publish test messages to a subject in the stream. |
| `personal-activity.yaml` | Run local JSONL, Gmail, GitHub Issues, Telegram Bot and HTTP Webhook in the same Pipeline. |

## Personal activity Pipeline

The same Pipeline writes records from five Sources into a local JSONL file and SQLite database. Work from a checkout with the repository directory layout intact.

1. Complete Gmail consent using the instructions below. Keep the generated `examples/live/gmail.credentials.json` and export `BOWERO_GMAIL_ACCOUNT` in the Runtime terminal.
2. Follow the Telegram guide and export `BOWERO_TELEGRAM_BOT_TOKEN` in the same terminal. Run one consumer for that bot. [Telegram Bot setup](../official/telegram_bot/README.md)
3. Set `repository` in `personal-activity.yaml` to a public GitHub repository with Issues enabled. [Standalone GitHub sample](github.yaml)

From the repository root, create the local Webhook token and validate the Pipeline. Omit `--once` when starting it, as it includes continuous Sources.

```bash
mkdir -p .state/personal-activity
test -s .state/personal-activity/webhook.token || (
  umask 077
  python3 -c 'import secrets; print(secrets.token_hex(24))' > .state/personal-activity/webhook.token
)
export BOWERO_WEBHOOK_TOKEN="$(cat .state/personal-activity/webhook.token)"
cargo run --locked -p bowero -- validate examples/live/personal-activity.yaml
cargo run --locked -p bowero -- run examples/live/personal-activity.yaml --state-dir .state/personal-activity
```

Send a test event from another terminal in the repository root. Sending the same command twice returns `202` both times and stores one row for that key. Query SQLite after the destinations have written the records. The `local_fixture` Source produces three rows and `events` produces one for this test. Counts from the connected services depend on their contents.

```bash
curl --fail-with-body --silent --show-error --write-out '%{http_code}\n' \
  -H "Authorization: Bearer $(cat .state/personal-activity/webhook.token)" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: personal-activity-001' \
  -d '{"title":"Runtime connected","category":"activity"}' \
  http://127.0.0.1:7799/events
sqlite3 examples/live/output/personal-activity.db \
  'SELECT source_instance_id, data_type, count(*) FROM records GROUP BY source_instance_id, data_type ORDER BY source_instance_id, data_type;'
```

The JSONL output is `examples/live/output/personal-activity.jsonl`. To switch hosts, stop the CLI with Ctrl+C, then run the Embedded example with the same configuration, environment and state directory.

```bash
cargo run --locked -p bowero-runtime --example embedded -- \
  examples/live/personal-activity.yaml --state-dir .state/personal-activity
```

## Telegram live acceptance

Create a dedicated bot and save its token as described in the Telegram Source guide. From the repository root, run this interactive acceptance test. [Telegram Bot setup](../official/telegram_bot/README.md)

```bash
export BOWERO_TELEGRAM_BOT_TOKEN="$(cat "$HOME/.config/bowero/telegram.token")"
cargo test --locked -p bowero --test live_connectors official_telegram_bot -- --ignored --exact --nocapture
```

Open the bot's private chat, click **Start**, and send each of the three test messages as the terminal prints it. Press Enter after each message is sent. The test runs the built-in Source, switches to the official plugin, then switches back using the same state. It checks that the offset advances and that every marker is stored exactly once.

## Gmail authorization

Follow the Google Cloud setup and consent steps in the Gmail Source guide. For the built-in Source from a source checkout, run the following commands from the repository root. [Gmail OAuth setup](../official/gmail/README.md)

```bash
export BOWERO_GMAIL_ACCOUNT=mailbox@example.com
python3 examples/live/gmail_authorize.py /path/to/desktop-client.json \
  "$BOWERO_GMAIL_ACCOUNT" examples/live/gmail.credentials.json
cargo run --locked -p bowero -- validate examples/live/gmail.yaml
cargo run --locked -p bowero -- run examples/live/gmail.yaml --state-dir .state/gmail
```

The built-in example writes to `examples/live/output/mail.db`. For renewal and authorization errors, follow the troubleshooting steps in the Gmail Source guide. [Gmail OAuth setup](../official/gmail/README.md#凭据续期与排查)

## Gmail restart acceptance

Run the acceptance test in an interactive terminal from the repository root. Keep `BOWERO_GMAIL_ACCOUNT` exported from the authorization step and use a dedicated test mailbox.

```bash
export BOWERO_GMAIL_CREDENTIALS_FILE="$PWD/examples/live/gmail.credentials.json"
cargo test --locked -p bowero --test live_connectors gmail -- --ignored --exact --nocapture
```

Follow each prompt to send an email with the printed subject. Confirm each message is visible in the test Inbox before pressing Enter. The test keeps the runtime stopped while the second email arrives, then starts it with the previous checkpoint. It checks that the checkpoint advances and both test emails still appear once after a further restart.

When retrying, set `BOWERO_GMAIL_INITIAL_SUBJECT` to the exact `BOWERO-GMAIL-<digits>-initial` subject received in the Inbox within the last 24 hours. The test generates a fresh subject for the second email.

Run `official_gmail` instead of `gmail` to switch from built-in to the official plugin after the first email, then switch back. A separate plugin run checks that the same two messages have equal records.
