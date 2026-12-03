# Bowero HTTP JSON Poller Source

Extract the plugin archive next to a Bowero Runtime 0.1.0 installation. Change `url` in `pipeline.yaml` to a GET endpoint. The sample expects a response such as `{"items":[{"id":"example-1","title":"Hello"}]}`. Set `items_pointer` to the empty string for a top-level array. Each item needs a string or integer ID at `id_pointer`.

```bash
bowero run /path/to/extracted-plugin/pipeline.yaml --state-dir .state/http-json
```

Identical records are accepted once. A changed item with the same upstream ID creates a new version. Preserve the state directory when restarting. The optional `token` setting references an environment variable as `${secret:HTTP_JSON_TOKEN}`. Use HTTPS when sending credentials outside loopback.

## Verify with a local HTTP endpoint

From the plugin directory, start this fixture in a separate terminal. Leave the sample URL set to `http://127.0.0.1:8800/items`.

```bash
mkdir -p http-fixture
printf '%s\n' '{"items":[{"id":"probe","title":"first"}]}' > http-fixture/items
python3 -m http.server 8800 --bind 127.0.0.1 --directory http-fixture
```

Run `bowero validate ./pipeline.yaml`, then start `bowero run ./pipeline.yaml --state-dir .state/http-json`. When the first row appears, change only the title in `http-fixture/items` to `second`. After another poll, expect both titles once with the same ID. Stop and restart with the same state directory to check deduplication.

```bash
sqlite3 -header -column ./output/activity.db "SELECT json_extract(record_json, '$.payload.id') AS upstream_id, json_extract(record_json, '$.payload.title') AS title FROM records WHERE data_type = 'http.json.v1';"
```

If there are no rows, check that the endpoint returns JSON, `items_pointer` selects an array, and each element has the ID selected by `id_pointer`.
