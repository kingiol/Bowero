# Bowero Slack Messages Source

Create a Slack app with `conversations.history` permission, invite it to the target channel, and set `BOWERO_SLACK_TOKEN` to the bot token. Replace `channel_id` in `pipeline.yaml` with the channel ID.

```bash
export BOWERO_SLACK_TOKEN='xoxb-token-from-your-secret-store'
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/slack
```

The Source reads one channel with Slack cursor pagination, stores the newest timestamp as an incremental boundary, and creates a new record version when a message payload changes. Use one Source Instance per channel and token scope.
