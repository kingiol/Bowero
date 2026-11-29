package main

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestGatewayAuthorizesOperations(t *testing.T) {
	const runtimeToken = "local-secret"
	backend := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+runtimeToken || r.Header.Get("Cookie") != "" {
			t.Error("gateway must use only its own credentials")
		}
		if r.Method == http.MethodPost {
			w.WriteHeader(http.StatusAccepted)
		}
		fmt.Fprint(w, `{"from":"runtime"}`)
	}))
	defer backend.Close()
	gateway, err := newGateway(backend.URL, runtimeToken, "viewer", "operator", "records")
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewTLSServer(gateway)
	defer server.Close()
	for _, step := range []struct {
		method, path, token string
		status              int
	}{
		{"GET", "/v1/status", "", 401},
		{"GET", "/v1/status", runtimeToken, 401},
		{"GET", "/v1/status", "viewer", 200},
		{"GET", "/v1/status", "records", 403},
		{"POST", "/v1/pipeline/start", "viewer", 403},
		{"POST", "/v1/pipeline/start", "operator", 202},
		{"POST", "/v1/pipeline/stop", "operator", 202},
		{"GET", "/v1/status?extra=1", "operator", 404},
		{"GET", "/v1/%73tatus", "operator", 404},
		{"GET", "/v1/records?limit=1", "operator", 403},
		{"GET", "/v1/records?limit=1", "records", 200},
		{"GET", "/healthz", "operator", 404},
	} {
		request, err := http.NewRequest(step.method, server.URL+step.path, nil)
		if err != nil {
			t.Fatal(err)
		}
		request.Header.Set("Authorization", "Bearer "+step.token)
		request.Header.Set("Cookie", "client-only=1")
		response, err := server.Client().Do(request)
		if err != nil {
			t.Fatal(err)
		}
		response.Body.Close()
		if response.StatusCode != step.status {
			t.Errorf("%s %s: got %d, want %d", step.method, step.path, response.StatusCode, step.status)
		}
	}
}

func TestGatewayControlsPackagedRuntime(t *testing.T) {
	binary := os.Getenv("BOWERO_BIN")
	if binary == "" {
		t.Skip("BOWERO_BIN is required for integration")
	}
	directory := t.TempDir()
	for _, file := range []string{"pipeline.yaml", "input.jsonl"} {
		data, err := os.ReadFile(filepath.Join("..", "offline", file))
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(directory, file), data, 0600); err != nil {
			t.Fatal(err)
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	command := exec.CommandContext(ctx, binary, "serve", "pipeline.yaml", "--supervised",
		"--listen", "127.0.0.1:0", "--no-start", "--state-dir", "state", "--records-sink", "database")
	command.Dir = directory
	command.Env = append(os.Environ(), "BOWERO_CONTROL_TOKEN=local-secret")
	command.Stderr = os.Stderr
	stdin, err := command.StdinPipe()
	if err != nil {
		t.Fatal(err)
	}
	stdout, err := command.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := command.Start(); err != nil {
		t.Fatal(err)
	}
	defer func() {
		stdin.Close()
		if err := command.Wait(); err != nil {
			t.Errorf("Runtime shutdown: %v", err)
		}
	}()
	var ready struct{ Address string }
	if err := json.NewDecoder(stdout).Decode(&ready); err != nil {
		t.Fatal(err)
	}
	gateway, err := newGateway("http://"+ready.Address, "local-secret", "viewer", "operator", "records")
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewTLSServer(gateway)
	defer server.Close()
	call := func(method, path, token string) *http.Response {
		t.Helper()
		request, err := http.NewRequestWithContext(ctx, method, server.URL+path, nil)
		if err != nil {
			t.Fatal(err)
		}
		request.Header.Set("Authorization", "Bearer "+token)
		response, err := server.Client().Do(request)
		if err != nil {
			t.Fatal(err)
		}
		return response
	}
	start := call("POST", "/v1/pipeline/start", "operator")
	start.Body.Close()
	if start.StatusCode != http.StatusAccepted {
		t.Fatalf("start returned %d", start.StatusCode)
	}
	for {
		status := call("GET", "/v1/status", "viewer")
		var result struct {
			Sinks map[string]struct{ Delivered int }
		}
		err := json.NewDecoder(status.Body).Decode(&result)
		status.Body.Close()
		if status.StatusCode != http.StatusOK || err != nil {
			t.Fatalf("status returned %d: %v", status.StatusCode, err)
		}
		if result.Sinks["database"].Delivered == 3 {
			break
		}
		time.Sleep(20 * time.Millisecond)
	}
	stop := call("POST", "/v1/pipeline/stop", "operator")
	stop.Body.Close()
	if stop.StatusCode != http.StatusAccepted {
		t.Fatalf("stop returned %d", stop.StatusCode)
	}

	cursor := ""
	ids := map[string]bool{}
	for i := 0; i < 4; i++ {
		path := "/v1/records?limit=1"
		if cursor != "" {
			path += "&cursor=" + cursor
		}
		response := call("GET", path, "records")
		var page struct {
			Records    []struct{ ID string }
			NextCursor string `json:"next_cursor"`
		}
		err := json.NewDecoder(response.Body).Decode(&page)
		response.Body.Close()
		if response.StatusCode != http.StatusOK || err != nil {
			t.Fatalf("read returned %d: %v", response.StatusCode, err)
		}
		if i == 3 {
			if len(page.Records) != 0 || page.NextCursor != cursor {
				t.Fatal("read at the end should keep the cursor")
			}
			break
		}
		if len(page.Records) != 1 || page.Records[0].ID == "" || ids[page.Records[0].ID] ||
			page.NextCursor == cursor || page.NextCursor == "" {
			t.Fatalf("unexpected page: %+v", page)
		}
		ids[page.Records[0].ID] = true
		cursor = page.NextCursor
	}
	expired := call("GET", "/v1/records?cursor="+strings.Repeat("0", 32)+cursor[32:], "records")
	expired.Body.Close()
	if expired.StatusCode != http.StatusGone {
		t.Fatalf("expired cursor returned %d", expired.StatusCode)
	}
}
