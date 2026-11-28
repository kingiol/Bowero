# Bowero GitHub Issues Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0.

Replace owner/repo with a public repository. An optional token setting may use a credential reference when anonymous requests are rate limited.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/github
```

For an existing Pipeline, preserve its ID, Source instance name, upstream configuration, destinations and state directory when moving between built-in and plugin deployment. Stop the Pipeline and drain pending deliveries before switching.
