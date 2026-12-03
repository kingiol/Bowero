# Bowero HTTP Webhook Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0.

Set BOWERO_WEBHOOK_TOKEN. Send JSON to http://127.0.0.1:7799/events using a Bearer token and an Idempotency-Key header.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/webhook
```

## Try a Slack event locally

Run the sample Pipeline above, or use `examples/live/webhook.yaml` with the built-in Source. Submit a fixture from another terminal using the same `BOWERO_WEBHOOK_TOKEN`:

```bash
curl -fsS http://127.0.0.1:7799/events \
  -H "Authorization: Bearer $BOWERO_WEBHOOK_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: slack:EvFixture01' \
  --data '{"team_id":"TFixture","event_id":"EvFixture01","event":{"type":"message","channel":"CFixture","ts":"1700000000.000001","text":"Fixture message"}}'
```

Replaying the same request, including after restarting with the same state directory, should return `202` and leave one `webhook.event.v1` record in SQLite. For a live Slack app, use a public HTTPS relay to verify Slack's signature against the raw request and answer Slack's URL verification challenge. For event callbacks, strip credentials, use `slack:<event_id>` as the idempotency key, and preserve the same body on retries. Acknowledge the event only after Bowero returns `202`, within Slack's three-second response window. Use the Slack Messages Source to evaluate channel history separately. [Slack Events API](https://docs.slack.dev/apis/events-api/#responding-to-events) · [Slack request verification](https://docs.slack.dev/authentication/verifying-requests-from-slack/) · [Slack Messages Source](../slack_messages/)

For an existing Pipeline, preserve its ID, Source instance name, upstream configuration, destinations and state directory when moving between built-in and plugin deployment. Stop the Pipeline and drain pending deliveries before switching.

## Verify the installed plugin

From the extracted plugin directory, set `BOWERO_WEBHOOK_TOKEN` in both terminals. Run `bowero validate ./pipeline.yaml`, then `bowero run ./pipeline.yaml --state-dir .state/webhook` in the first terminal. In the second terminal, send this request twice:

```bash
curl --silent --show-error --write-out '\n%{http_code}\n' http://127.0.0.1:7799/events \
  -H "Authorization: Bearer $BOWERO_WEBHOOK_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: webhook-probe-01' \
  --data '{"fixture":"first"}'
```

Both responses should be `202`. Send it again with `{"fixture":"changed"}` and the same key to check for `409`. Stop and restart with the same state directory, then send the original request. Expect `202` and one record in the output database.

```bash
sqlite3 ./output/webhook.db "SELECT count(*) FROM records WHERE data_type = 'webhook.event.v1' AND json_extract(record_json, '$.source.external_id') = 'webhook-probe-01';"
```

If the request cannot connect, check that the Runtime is listening on the configured loopback port. A `401` calls for checking the token in both terminals. A `503` can be retried with the original key and body after the Runtime recovers.
