//go:build bowero_embedded && cgo

package bowero

/*
#include <stdbool.h>
#include <stddef.h>
#include <stdlib.h>

typedef struct BoweroEmbedded BoweroEmbedded;

char *bowero_embedded_open(const char *config, const char *state_dir, const char *records_sink, BoweroEmbedded **handle);
char *bowero_embedded_call(BoweroEmbedded *handle, const char *operation, bool once, const char *cursor, size_t limit);
char *bowero_embedded_close(BoweroEmbedded *handle);
void bowero_embedded_free(char *response);
*/
import "C"

import (
	"encoding/json"
	"strings"
	"sync"
	"unsafe"
)

// EmbeddedError is a Bowero Runtime error.
type EmbeddedError struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

func (e *EmbeddedError) Error() string {
	return e.Code + ": " + e.Message
}

// EmbeddedClient owns a Pipeline and its state directory. Call Close when finished.
type EmbeddedClient struct {
	state *nativeState
}

type nativeState struct {
	mu     sync.Mutex
	handle *C.BoweroEmbedded
}

// Open loads a Pipeline in this process. Call Start to run it.
// Pass an empty recordsSink to disable record reads.
func Open(config, stateDir, recordsSink string) (*EmbeddedClient, error) {
	configText, err := cString(config)
	if err != nil {
		return nil, err
	}
	defer C.free(unsafe.Pointer(configText))
	stateText, err := cString(stateDir)
	if err != nil {
		return nil, err
	}
	defer C.free(unsafe.Pointer(stateText))
	sinkText, err := optionalString(recordsSink)
	if err != nil {
		return nil, err
	}
	defer C.free(unsafe.Pointer(sinkText))

	var handle *C.BoweroEmbedded
	if err := decode(C.bowero_embedded_open(configText, stateText, sinkText, &handle), nil); err != nil {
		return nil, err
	}
	return &EmbeddedClient{state: &nativeState{handle: handle}}, nil
}

func (r *EmbeddedClient) Start(once bool) error {
	return r.call("start", once, "", 0, nil)
}

func (r *EmbeddedClient) Status() (Status, error) {
	var status Status
	err := r.call("status", false, "", 0, &status)
	return status, err
}

func (r *EmbeddedClient) Stop() error {
	return r.call("stop", false, "", 0, nil)
}

func (r *EmbeddedClient) Records(cursor string, limit int) (RecordPage, error) {
	if limit == 0 {
		limit = 50
	}
	if limit < 1 || limit > 100 {
		return RecordPage{}, &EmbeddedError{Code: "invalid_config", Message: "Record page limit must be between 1 and 100"}
	}
	var page RecordPage
	err := r.call("records", false, cursor, limit, &page)
	return page, err
}

func (r *EmbeddedClient) Close() error {
	if r.state == nil {
		return nil
	}
	r.state.mu.Lock()
	defer r.state.mu.Unlock()
	if r.state.handle == nil {
		return nil
	}
	handle := r.state.handle
	r.state.handle = nil
	return decode(C.bowero_embedded_close(handle), nil)
}

func (r *EmbeddedClient) call(operation string, once bool, cursor string, limit int, target any) error {
	closed := &EmbeddedError{Code: "runtime_closed", Message: "The embedded runtime is closed"}
	if r.state == nil {
		return closed
	}
	r.state.mu.Lock()
	defer r.state.mu.Unlock()
	if r.state.handle == nil {
		return closed
	}
	command := C.CString(operation)
	defer C.free(unsafe.Pointer(command))
	cursorText, err := optionalString(cursor)
	if err != nil {
		return err
	}
	defer C.free(unsafe.Pointer(cursorText))
	return decode(C.bowero_embedded_call(r.state.handle, command, C.bool(once), cursorText, C.size_t(limit)), target)
}

func cString(value string) (*C.char, error) {
	if strings.ContainsRune(value, 0) {
		return nil, &EmbeddedError{Code: "invalid_input", Message: "Strings must not contain NUL bytes"}
	}
	return C.CString(value), nil
}

func optionalString(value string) (*C.char, error) {
	if value == "" {
		return nil, nil
	}
	return cString(value)
}

func decode(text *C.char, target any) error {
	if text == nil {
		return &EmbeddedError{Code: "runtime_response", Message: "The embedded runtime returned no result"}
	}
	defer C.bowero_embedded_free(text)
	var envelope struct {
		Value json.RawMessage `json:"value"`
		Error *EmbeddedError  `json:"error"`
	}
	if err := json.Unmarshal([]byte(C.GoString(text)), &envelope); err != nil {
		return err
	}
	if envelope.Error != nil {
		return envelope.Error
	}
	if target != nil {
		return json.Unmarshal(envelope.Value, target)
	}
	return nil
}
