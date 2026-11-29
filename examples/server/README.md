# Self-hosted Bowero control gateway

Run the gateway beside a Runtime with one configured Pipeline. The Runtime keeps its loopback listener. The gateway exposes HTTPS status, lifecycle operations and optional record reads to the network.

Supply a TLS certificate chain and private key for the hostname clients will use. Generate a distinct random value for each token, such as with `openssl rand -hex 32`, and load the values from your service manager or secret store.

| Variable | Where it is used |
| --- | --- |
| `BOWERO_CONTROL_TOKEN` | Runtime and gateway. Kept on the server |
| `BOWERO_REMOTE_STATUS_TOKEN` | Gateway and clients with status access |
| `BOWERO_REMOTE_OPERATOR_TOKEN` | Gateway and clients allowed to view status, start and stop |
| `BOWERO_REMOTE_RECORDS_TOKEN` | Optional. Gateway and clients allowed to read records |

Start the Runtime as its own service:

```sh
bowero serve /path/to/pipeline.yaml --state-dir /path/to/state --listen 127.0.0.1:7788
```

From `examples/server` in the repository or Runtime archive, build the gateway with Go 1.23 or later and run it as a second service:

```sh
go build -o bowero-gateway .
./bowero-gateway -listen :8443 -runtime http://127.0.0.1:7788 \
  -cert /path/to/cert.pem -key /path/to/key.pem
```

Use the HTTPS origin with the status or operator token:

```sh
curl --fail --header "Authorization: Bearer $BOWERO_REMOTE_STATUS_TOKEN" \
  https://bowero.example.org:8443/v1/status
```

The operator token also permits `POST /v1/pipeline/start` and `POST /v1/pipeline/stop`. A `202` acknowledges a lifecycle request. Query status for the result. Install plugins and configure upstream credentials on the Runtime host through local deployment.

## Read records

Choose one built-in `sqlite` Sink from the Pipeline, such as `database`. Add `--records-sink database` to the Runtime command and set `BOWERO_REMOTE_RECORDS_TOKEN` for the gateway.

```sh
curl --fail --header "Authorization: Bearer $BOWERO_REMOTE_RECORDS_TOKEN" \
  'https://bowero.example.org:8443/v1/records?limit=50'
```

The response contains `records` and `next_cursor`. Store a page and its cursor together. Continue with the same endpoint and URL-encode the cursor as the `cursor` query parameter. Upsert by record ID if a page is retried. An empty page can retain its cursor so the next poll can resume after the last result. A `410 record_cursor_expired` response means to rebuild the local view from the first available page.

The feed backfills existing records for the selected Pipeline on first startup and indexes new SQLite Sink writes in the same transaction. Keep the database and its feed tables together for backups. To replace the database, stop the Runtime first so the feed can be initialized when it reopens. The SQLite Sink's retention determines the available history.
