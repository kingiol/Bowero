package main

import (
	"context"
	"fmt"
	"log"
	"os"
	"time"

	bowero "github.com/kingiol/Bowero/sdks/go"
)

func main() {
	endpoint := valueOrDefault("BOWERO_ENDPOINT", "http://127.0.0.1:7788")
	token := os.Getenv("BOWERO_CONTROL_TOKEN")
	client, err := bowero.NewClient(endpoint, token)
	if err != nil {
		log.Fatal(err)
	}

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()

	if err := client.Start(ctx); err != nil {
		log.Fatal(err)
	}

	delivered := false
	for {
		status, err := client.Status(ctx)
		if err != nil {
			log.Fatal(err)
		}
		if status.Sinks["database"].Delivered >= 3 {
			delivered = true
			break
		}
		if ctx.Err() != nil {
			break
		}
		time.Sleep(100 * time.Millisecond)
	}
	if !delivered {
		log.Fatal("timed out waiting for three delivered records")
	}

	page, err := client.Records(ctx, "", 10)
	if err != nil {
		log.Fatal(err)
	}
	for _, record := range page.Records {
		fmt.Printf("%s\n", record.ID)
	}

	if err := client.Stop(ctx); err != nil {
		log.Fatal(err)
	}
}

func valueOrDefault(name, fallback string) string {
	if value := os.Getenv(name); value != "" {
		return value
	}
	return fallback
}
