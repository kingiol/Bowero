# Bowero NATS JetStream Source

Extract this official plugin for the same platform as Bowero Runtime 0.1.0.

Configure a JetStream server with a stream and a named pull consumer using explicit acknowledgement. Set url, stream and consumer in the sample Pipeline.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/jetstream
```

For an existing Pipeline, preserve its ID, Source instance name, upstream configuration, destinations and state directory when moving between built-in and plugin deployment. Stop the Pipeline and drain pending deliveries before switching.
