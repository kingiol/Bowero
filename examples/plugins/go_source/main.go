package main

import (
	"bufio"
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"time"
)

const (
	sourceType = "example.go.source"
	maxFrame   = 4 * 1024 * 1024
)

type message struct {
	Version string          `json:"jsonrpc"`
	ID      *uint64         `json:"id"`
	Method  string          `json:"method"`
	Params  json.RawMessage `json:"params"`
	Result  json.RawMessage `json:"result"`
	Error   *struct {
		Code int    `json:"code"`
		Data string `json:"data"`
	} `json:"error"`
}

type protocol struct {
	in     chan message
	closed chan struct{}
	out    io.Writer
	nextID uint64
}

func startProtocol(input io.Reader, output io.Writer) *protocol {
	rpc := &protocol{in: make(chan message), closed: make(chan struct{}), out: output}
	go func() {
		defer close(rpc.closed)
		defer close(rpc.in)
		scanner := bufio.NewScanner(input)
		scanner.Buffer(nil, maxFrame+1)
		scanner.Split(func(data []byte, atEOF bool) (int, []byte, error) {
			if end := bytes.IndexByte(data, '\n'); end >= 0 {
				return end + 1, data[:end], nil
			}
			if atEOF && len(data) > 0 {
				return 0, nil, io.ErrUnexpectedEOF
			}
			return 0, nil, nil
		})
		for scanner.Scan() {
			var frame message
			if json.Unmarshal(scanner.Bytes(), &frame) != nil || frame.Version != "2.0" {
				break
			}
			rpc.in <- frame
		}
	}()
	return rpc
}

func (rpc *protocol) send(fields map[string]any) error {
	fields["jsonrpc"] = "2.0"
	frame, err := json.Marshal(fields)
	if err != nil || len(frame) > maxFrame {
		return errors.New("cannot encode Source protocol frame")
	}
	_, err = rpc.out.Write(append(frame, '\n'))
	return err
}

func (rpc *protocol) call(method string, params any, result any) (string, error) {
	rpc.nextID++
	if err := rpc.send(map[string]any{"id": rpc.nextID, "method": method, "params": params}); err != nil {
		return "", err
	}
	reply, ok := <-rpc.in
	if !ok || reply.ID == nil || *reply.ID != rpc.nextID || reply.Method != "" {
		return "", errors.New("missing or invalid Runtime response")
	}
	if reply.Error != nil && reply.Error.Code != 0 && reply.Error.Data != "" && reply.Result == nil {
		return reply.Error.Data, nil
	}
	if reply.Error != nil || reply.Result == nil {
		return "", errors.New("invalid Runtime response")
	}
	if result == nil {
		if !bytes.Equal(reply.Result, []byte("null")) {
			return "", errors.New("expected a null Runtime result")
		}
	} else if err := json.Unmarshal(reply.Result, result); err != nil {
		return "", errors.New("invalid Runtime result")
	}
	return "", nil
}

type cursor struct {
	Snapshot string `json:"snapshot"`
	Line     int    `json:"line"`
}

func run(rpc *protocol) error {
	initial, ok := <-rpc.in
	if !ok {
		return errors.New("missing or invalid initialization frame")
	}
	var init struct {
		Version int    `json:"protocol_version"`
		Role    string `json:"role"`
		Once    *bool  `json:"once"`
		Config  struct {
			Records []json.RawMessage `json:"records"`
		} `json:"config"`
	}
	if initial.ID == nil || initial.Method != "initialize" || initial.Result != nil || initial.Error != nil ||
		json.Unmarshal(initial.Params, &init) != nil || init.Version != 2 || init.Role != "source" || init.Once == nil {
		return errors.New("incompatible Source initialization")
	}
	if init.Config.Records == nil {
		return rpc.send(map[string]any{"id": *initial.ID, "error": map[string]any{
			"code": -32000, "message": "Expected config.records array", "data": "invalid_config",
		}})
	}
	if err := rpc.send(map[string]any{"id": *initial.ID, "result": map[string]any{
		"protocol_version": 2, "role": "source", "name": sourceType,
	}}); err != nil {
		return err
	}

	finish := func(result map[string]string) error {
		return rpc.send(map[string]any{"method": "source.finished", "params": result})
	}
	snapshot, err := json.Marshal(init.Config.Records)
	if err != nil {
		return finish(map[string]string{"error": "invalid_config"})
	}
	identity := fmt.Sprintf("%x", sha256.Sum256(snapshot))
	var saved *cursor
	code, err := rpc.call("source.cursor", nil, &saved)
	if err != nil {
		return err
	}
	if code != "" {
		return finish(map[string]string{"error": code})
	}
	start := 0
	if saved != nil && saved.Snapshot == identity {
		if saved.Line < 0 || saved.Line > len(init.Config.Records) {
			return finish(map[string]string{"error": "invalid_config"})
		}
		start = saved.Line
	}

	for index, payload := range init.Config.Records[start:] {
		line := start + index + 1
		params := map[string]any{
			"record": map[string]any{
				"external_id": fmt.Sprintf("%s:%d", identity, line),
				"kind":        "snapshot", "data_type": "example.item.v1", "payload": payload,
			},
			"cursor": cursor{Snapshot: identity, Line: line},
		}
		for {
			code, err := rpc.call("source.accept", params, nil)
			if err != nil {
				return err
			}
			if code == "" {
				break
			}
			if code != "capacity_reached" {
				return finish(map[string]string{"error": code})
			}
			if *init.Once {
				var pending *bool
				code, err = rpc.call("source.pending", nil, &pending)
				if err != nil {
					return err
				}
				if code != "" {
					return finish(map[string]string{"error": code})
				}
				if pending == nil {
					return errors.New("missing pending delivery status")
				}
				if !*pending {
					return finish(map[string]string{"error": "delivery_failed"})
				}
			}
			select {
			case <-rpc.closed:
				return nil
			case <-time.After(100 * time.Millisecond):
			}
		}
	}
	return finish(map[string]string{"exit": "finished"})
}

func main() {
	if err := run(startProtocol(os.Stdin, os.Stdout)); err != nil {
		fmt.Fprintln(os.Stderr, "Source stopped:", err)
		os.Exit(1)
	}
}
