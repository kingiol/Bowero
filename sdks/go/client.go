// Package bowero controls a local Bowero Standalone runtime.
package bowero

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"
)

type Phase string

const (
	Stopped  Phase = "stopped"
	Starting Phase = "starting"
	Running  Phase = "running"
	Degraded Phase = "degraded"
	Stopping Phase = "stopping"
	Failed   Phase = "failed"
)

type SourceStatus struct {
	LastAcceptedAt *time.Time `json:"last_accepted_at"`
	ErrorCode      *string    `json:"error_code"`
	Filtered       int64      `json:"filtered"`
}

type SinkStatus struct {
	Pending             int64   `json:"pending"`
	Delivered           int64   `json:"delivered"`
	NeedsAttention      int64   `json:"needs_attention"`
	ErrorCode           *string `json:"error_code"`
	AttentionDeliveryID *string `json:"attention_delivery_id"`
}

type Status struct {
	PipelineID string                  `json:"pipeline_id"`
	Phase      Phase                   `json:"phase"`
	Sources    map[string]SourceStatus `json:"sources"`
	Sinks      map[string]SinkStatus   `json:"sinks"`
}

type APIError struct {
	StatusCode int    `json:"-"`
	Code       string `json:"code"`
	Message    string `json:"message"`
}

func (e *APIError) Error() string {
	return fmt.Sprintf("Bowero API %d (%s): %s", e.StatusCode, e.Code, e.Message)
}

type Client struct {
	endpoint string
	token    string
	http     *http.Client
}

// NewClient creates a client for a numeric loopback HTTP endpoint.
func NewClient(endpoint, token string) (*Client, error) {
	u, err := url.Parse(endpoint)
	if err != nil || u.Scheme != "http" || !net.ParseIP(u.Hostname()).IsLoopback() ||
		u.User != nil || u.RawQuery != "" || u.Fragment != "" || (u.Path != "" && u.Path != "/") {
		return nil, fmt.Errorf("Bowero requires a loopback HTTP endpoint")
	}
	if strings.TrimSpace(token) == "" || strings.ContainsAny(token, "\r\n") {
		return nil, fmt.Errorf("Bowero requires a valid control token")
	}
	client := &http.Client{
		Timeout:       10 * time.Second,
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}
	return &Client{endpoint: strings.TrimSuffix(u.String(), "/"), token: token, http: client}, nil
}

func (c *Client) Status(ctx context.Context) (Status, error) {
	var status Status
	err := c.request(ctx, http.MethodGet, "/v1/status", &status)
	return status, err
}

func (c *Client) Start(ctx context.Context) error {
	return c.request(ctx, http.MethodPost, "/v1/pipeline/start", nil)
}

func (c *Client) Stop(ctx context.Context) error {
	return c.request(ctx, http.MethodPost, "/v1/pipeline/stop", nil)
}

func (c *Client) request(ctx context.Context, method, path string, out any) error {
	req, err := http.NewRequestWithContext(ctx, method, c.endpoint+path, nil)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+c.token)
	req.Header.Set("Accept", "application/json")
	resp, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	reader := io.LimitReader(resp.Body, 1024*1024+1)
	if resp.StatusCode != http.StatusOK && (out != nil || resp.StatusCode != http.StatusAccepted) {
		apiErr := &APIError{StatusCode: resp.StatusCode}
		if json.NewDecoder(reader).Decode(apiErr) != nil || apiErr.Code == "" {
			apiErr.Code = "invalid_response"
			apiErr.Message = "Unexpected response from the runtime"
		}
		return apiErr
	}
	if out != nil {
		if err := json.NewDecoder(reader).Decode(out); err != nil {
			return fmt.Errorf("decode Bowero status: %w", err)
		}
	} else {
		_, _ = io.Copy(io.Discard, reader)
	}
	return nil
}
