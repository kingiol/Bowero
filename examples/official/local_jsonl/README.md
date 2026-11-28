# Bowero Local JSONL Source

Install this archive for the same platform as Bowero Runtime 0.1.0. The Source uses plugin protocol 2. Extract the archive and pass its `pipeline.yaml` to a previously built `bowero` executable.

```bash
bowero validate /path/to/extracted-plugin/pipeline.yaml
bowero run /path/to/extracted-plugin/pipeline.yaml --once --state-dir .state/local-jsonl
```

The bundled fixture produces three records under `output/`. The manifest's `path` configuration is relative to the Pipeline file. For an existing Pipeline, keep its ID, Source instance name, input file, destinations and state directory. Stop the pipeline and drain pending deliveries before switching to or from the built-in Source.
