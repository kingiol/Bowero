package bowero

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"
)

func TestTypedError(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/v1/status" || r.Header.Get("Authorization") != "Bearer token" {
			t.Error("unexpected status request")
		}
		w.WriteHeader(http.StatusUnauthorized)
		fmt.Fprint(w, `{"code":"unauthorized","message":"Invalid token"}`)
	}))
	defer server.Close()
	client, err := NewClient(server.URL, "token")
	if err != nil {
		t.Fatal(err)
	}
	_, err = client.Status(context.Background())
	var apiError *APIError
	if !errors.As(err, &apiError) || apiError.Code != "unauthorized" || apiError.StatusCode != 401 {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestRemoteClientUsesHTTPS(t *testing.T) {
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/v1/status" || r.Header.Get("Authorization") != "Bearer service-token" {
			t.Error("unexpected remote request")
		}
		fmt.Fprint(w, `{"pipeline_id":"remote","phase":"running"}`)
	}))
	defer server.Close()
	if _, err := NewClient(server.URL, "service-token"); err == nil {
		t.Fatal("local client accepted an HTTPS origin")
	}
	if _, err := NewRemoteClient("http://127.0.0.1:7788", "service-token"); err == nil {
		t.Fatal("remote client accepted cleartext HTTP")
	}
	client, err := Connect(server.URL, "service-token")
	if err != nil {
		t.Fatal(err)
	}
	client.http.Transport = server.Client().Transport
	result, err := client.Status(context.Background())
	if err != nil || result.PipelineID != "remote" || result.Phase != Running {
		t.Fatalf("unexpected remote response: %+v (%v)", result, err)
	}
}

func TestConnectRejectsNonLoopbackHTTP(t *testing.T) {
	if _, err := Connect("http://example.org", "token"); err == nil {
		t.Fatal("Connect accepted non-loopback cleartext HTTP")
	}
}

func TestStandaloneWithExternalPlugins(t *testing.T) {
	binary := os.Getenv("BOWERO_BIN")
	if binary == "" {
		t.Skip("BOWERO_BIN is required for integration")
	}
	dir := t.TempDir()
	for _, file := range []string{"pipeline.yaml", "python_source/plugin.yaml", "python_source/source.py",
		"python_sink/plugin.yaml", "python_sink/sink.py"} {
		contents, err := os.ReadFile(filepath.Join("../../examples/plugins", file))
		if err != nil {
			t.Fatal(err)
		}
		target := filepath.Join(dir, file)
		if err := os.MkdirAll(filepath.Dir(target), 0700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(target, contents, 0700); err != nil {
			t.Fatal(err)
		}
	}
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	addr := listener.Addr().String()
	listener.Close()
	token := "go-integration-token"
	process := exec.Command(binary, "serve", "pipeline.yaml", "--listen", addr, "--no-start",
		"--state-dir", "state", "--records-sink", "database")
	process.Dir = dir
	process.Env = append(os.Environ(), "BOWERO_CONTROL_TOKEN="+token)
	process.Stderr = os.Stderr
	if err := process.Start(); err != nil {
		t.Fatal(err)
	}
	done := make(chan error, 1)
	go func() { done <- process.Wait() }()
	t.Cleanup(func() {
		_ = process.Process.Signal(os.Interrupt)
		select {
		case <-done:
		case <-time.After(12 * time.Second):
			_ = process.Process.Kill()
			<-done
		}
	})
	client, err := Connect("http://"+addr, token)
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
	defer cancel()
	waitFor := func(predicate func(Status) bool) {
		t.Helper()
		for ctx.Err() == nil {
			status, err := client.Status(ctx)
			if err == nil && predicate(status) {
				return
			}
			time.Sleep(25 * time.Millisecond)
		}
		t.Fatal("timed out waiting for pipeline status")
	}
	waitFor(func(s Status) bool { return s.Phase == Stopped })
	rejected, _ := NewClient("http://"+addr, "incorrect-token")
	_, err = rejected.Status(ctx)
	var apiErr *APIError
	if !errors.As(err, &apiErr) || apiErr.StatusCode != 401 {
		t.Fatalf("expected 401, got %v", err)
	}
	for range 2 {
		if err := client.Start(ctx); err != nil {
			t.Fatal(err)
		}
		waitFor(func(s Status) bool {
			return s.Sinks["database"].Delivered == 3 && s.Sinks["custom_sink"].Delivered == 3
		})
		if err := client.Start(ctx); err != nil {
			t.Fatal(err)
		}
		if err := client.Stop(ctx); err != nil {
			t.Fatal(err)
		}
		waitFor(func(s Status) bool { return s.Phase == Stopped })
	}
	if err := client.Stop(ctx); err != nil {
		t.Fatal(err)
	}
	first, err := client.Records(ctx, "", 1)
	if err != nil || len(first.Records) != 1 || first.NextCursor == nil {
		t.Fatalf("unexpected first page: %+v (%v)", first, err)
	}
	remainder, err := client.Records(ctx, *first.NextCursor, 0)
	if err != nil || len(remainder.Records) != 2 || remainder.Records[0].ID == first.Records[0].ID {
		t.Fatalf("unexpected remaining records: %+v (%v)", remainder, err)
	}
	cancelled, stop := context.WithCancel(ctx)
	stop()
	if _, err := client.Status(cancelled); !errors.Is(err, context.Canceled) {
		t.Fatalf("expected cancellation, got %v", err)
	}
	for file, table := range map[string]string{"activity.db": "records", "plugin.db": "output"} {
		database := filepath.Join(dir, "output", file)
		if _, err := os.Stat(database); err != nil {
			t.Fatal(err)
		}
		output, err := exec.Command("sqlite3", database, "SELECT count(*) FROM "+table).CombinedOutput()
		if err != nil || string(output) != "3\n" {
			t.Fatalf("unexpected SQLite result for %s: %q (%v)", file, output, err)
		}
	}
}
