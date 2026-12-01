//go:build bowero_embedded && cgo

package embedded_test

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"
	"time"

	bowero "github.com/kingiol/Bowero/sdks/go"
	"github.com/kingiol/Bowero/sdks/go/embedded"
)

func TestFinitePipelineAndReopen(t *testing.T) {
	dir := t.TempDir()
	fixtures := os.Getenv("BOWERO_FIXTURES")
	if fixtures == "" {
		fixtures = filepath.Join("..", "..", "..", "examples")
	}
	for _, name := range []string{"pipeline.yaml", "input.jsonl"} {
		data, err := os.ReadFile(filepath.Join(fixtures, "offline", name))
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(dir, name), data, 0600); err != nil {
			t.Fatal(err)
		}
	}

	config := filepath.Join(dir, "pipeline.yaml")
	state := filepath.Join(dir, "state")
	open := func() (*bowero.EmbeddedClient, error) {
		return bowero.Open(config, state, "database")
	}
	runtime, err := open()
	if err != nil {
		t.Fatal(err)
	}
	defer runtime.Close()

	status, err := runtime.Status()
	if err != nil || status.Phase != bowero.Stopped {
		t.Fatalf("initial status = %+v, %v", status, err)
	}
	if other, err := open(); err == nil {
		other.Close()
		t.Fatal("a second Runtime acquired the same state")
	}
	if err := runtime.Start(true); err != nil {
		t.Fatal(err)
	}
	waitForDelivery(t, runtime)
	if err := runtime.Stop(); err != nil {
		t.Fatal(err)
	}
	first, err := runtime.Records("", 1)
	if err != nil || len(first.Records) != 1 || first.NextCursor == nil {
		t.Fatalf("first page = %+v, %v", first, err)
	}
	rest, err := runtime.Records(*first.NextCursor, 0)
	if err != nil {
		t.Fatal(err)
	}
	var titles []string
	for _, record := range append(first.Records, rest.Records...) {
		var payload struct{ Title string }
		if err := json.Unmarshal(record.Payload, &payload); err != nil {
			t.Fatal(err)
		}
		titles = append(titles, payload.Title)
	}
	if !reflect.DeepEqual(titles, []string{"Morning notes", "Open source issue", "Project recap"}) {
		t.Fatalf("titles = %v", titles)
	}
	for range 2 {
		if err := runtime.Close(); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := runtime.Status(); err == nil {
		t.Fatal("a closed Runtime returned status")
	}

	reopened, err := embedded.Open(config, state, "database")
	if err != nil {
		t.Fatal(err)
	}
	defer reopened.Close()
	if err := reopened.Start(true); err != nil {
		t.Fatal(err)
	}
	waitForDelivery(t, reopened)
	page, err := reopened.Records("", 0)
	if err != nil || len(page.Records) != 3 {
		t.Fatalf("reopened page = %+v, %v", page, err)
	}
}

func waitForDelivery(t *testing.T, runtime *bowero.EmbeddedClient) {
	t.Helper()
	deadline := time.Now().Add(10 * time.Second)
	for time.Now().Before(deadline) {
		status, err := runtime.Status()
		if err != nil {
			t.Fatal(err)
		}
		if status.Phase == bowero.Stopped || status.Phase == bowero.Failed {
			if status.Phase != bowero.Stopped || status.Sinks["database"].Delivered != 3 {
				t.Fatalf("final status = %+v", status)
			}
			return
		}
		time.Sleep(20 * time.Millisecond)
	}
	t.Fatal("Pipeline did not finish")
}
