# Bowero HTTP JSON Poller Source

Extract the plugin archive next to a Bowero Runtime 0.1.0 installation. Change `url` in `pipeline.yaml` to a GET endpoint. The sample expects a response such as `{"items":[{"id":"example-1","title":"Hello"}]}`. Set `items_pointer` to the empty string for a top-level array. Each item needs a string or integer ID at `id_pointer`.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/http-json
```

Identical records are accepted once. A changed item with the same upstream ID creates a new version. Preserve the state directory when restarting. The optional `token` setting references an environment variable as `${secret:HTTP_JSON_TOKEN}`. Use HTTPS when sending credentials outside loopback.
