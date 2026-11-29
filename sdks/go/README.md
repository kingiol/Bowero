# Bowero Go SDK

Start a compatible local runtime using `bowero serve CONFIG --no-start` and set the same control token for your client and server.

After the version is available through Go Modules, add it to an application with:

```bash
go get github.com/kingiol/Bowero/sdks/go@v0.1.0
```

```go
package main

import (
    "context"
    "log"
    "os"

    "github.com/kingiol/Bowero/sdks/go"
)

func main() {
    client, err := bowero.NewClient("http://127.0.0.1:7788", os.Getenv("BOWERO_CONTROL_TOKEN"))
    if err != nil {
        log.Fatal(err)
    }
    ctx := context.Background()
    if err := client.Start(ctx); err != nil {
        log.Fatal(err)
    }
    status, err := client.Status(ctx)
    if err != nil {
        log.Fatal(err)
    }
    log.Printf("%s is %s", status.PipelineID, status.Phase)
}
```

Start and Stop acknowledge the requested transition. Use Status to observe completion.

To connect to a [self-hosted gateway](../../examples/server/), use `bowero.NewRemoteClient("https://bowero.example.org:8443", serviceToken)`. Use a service token for the gateway. `bowero.NewClient` keeps the loopback HTTP requirement for a local Runtime.

Use the records token with `client.Records(ctx, cursor, limit)` when the gateway publishes a record feed. An empty cursor starts from the first available record. Use `page.NextCursor` for the next call and restart from the beginning if the service returns `record_cursor_expired`.
