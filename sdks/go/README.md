# Bowero Go SDK

Use `bowero.Open` to load a Pipeline in-process or `bowero.Connect` to use a running service. For local HTTP, start a compatible runtime using `bowero serve CONFIG --no-start` and set the same control token for your client and server.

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
    client, err := bowero.Connect("http://127.0.0.1:7788", os.Getenv("BOWERO_CONTROL_TOKEN"))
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

To connect to a [self-hosted gateway](../../examples/server/), use `bowero.Connect("https://bowero.example.org:8443", serviceToken)`. A plain HTTP endpoint must be loopback.

Use the records token with `client.Records(ctx, cursor, limit)` when the gateway publishes a record feed. An empty cursor starts from the first available record. Use `page.NextCursor` for the next call and restart from the beginning if the service returns `record_cursor_expired`.

## Embedded Runtime

Use `bowero.Open` from the same SDK package. The release tag includes the Rust static libraries for macOS arm64 and Linux x86_64 with glibc. Build an application that calls `Open` with cgo enabled and the `bowero_embedded` build tag.

```bash
CGO_ENABLED=1 go build -tags bowero_embedded .
```

The linked Go executable contains the Runtime. Code can choose between `bowero.Open` and `bowero.Connect` at startup. An application that only calls `Connect` can build without cgo.

```go
runtime, err := bowero.Open("pipeline.yaml", "state", "database")
if err != nil {
    return err
}
defer runtime.Close()
if err := runtime.Start(false); err != nil {
    return err
}
```

`Records` reads committed records from the selected SQLite Sink. `Stop` requests a Pipeline stop and `Close` waits for shutdown and releases the state directory. External plugins still run as child processes. The root Go package continues to provide the pure Go HTTP client.

For development from a source checkout before publication, run `scripts/package-go-embedded.sh dist` from the repository root and extract the generated archive into the local `sdks/go` directory. This generates the linker configuration and library for the build host.
