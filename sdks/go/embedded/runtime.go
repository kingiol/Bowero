//go:build bowero_embedded && cgo

// Package embedded provides compatibility names for the Bowero in-process client.
package embedded

import "github.com/kingiol/Bowero/sdks/go"

// Error is a Bowero Runtime error.
type Error = bowero.EmbeddedError

// Runtime owns a Pipeline and its state directory.
type Runtime = bowero.EmbeddedClient

// Open loads a Pipeline in this process.
func Open(config, stateDir, recordsSink string) (*Runtime, error) {
	return bowero.Open(config, stateDir, recordsSink)
}
