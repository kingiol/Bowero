# Bowero Telegram Bot Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0.

Set BOWERO_TELEGRAM_BOT_TOKEN for a dedicated test bot. Send a message to that bot while the Pipeline is running.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/telegram
```

For an existing Pipeline, preserve its ID, Source instance name, upstream configuration, destinations and state directory when moving between built-in and plugin deployment. Stop the Pipeline and drain pending deliveries before switching.
