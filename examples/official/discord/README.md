# Bowero Discord Source

Extract this official plugin for the same platform as Bowero Runtime. The Source polls one Discord channel through the Bot API and keeps a durable message ID cursor.

Create a bot with the `View Channel` and `Read Message History` permissions. Set the bot token through `${secret:BOWERO_DISCORD_BOT_TOKEN}` and replace `channel_id` with the target channel ID.

```bash
export BOWERO_DISCORD_BOT_TOKEN='bot-token-from-your-secret-store'
bowero validate ./pipeline.yaml
bowero run ./pipeline.yaml --state-dir .state/discord
```

Message edits create a new record version. Repeated polling uses the stored last message ID and does not re-emit unchanged messages.
