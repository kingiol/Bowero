// Package bowero opens in-process Pipelines and connects to Standalone runtimes.
package bowero

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"strconv"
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

type Record struct {
	Version    uint            `json:"version"`
	ID         string          `json:"id"`
	PipelineID string          `json:"pipeline_id"`
	Source     SourceRef       `json:"source"`
	Kind       string          `json:"kind"`
	DataType   string          `json:"data_type"`
	OccurredAt *time.Time      `json:"occurred_at"`
	IngestedAt time.Time       `json:"ingested_at"`
	Payload    json.RawMessage `json:"payload"`
	Attributes json.RawMessage `json:"attributes"`
	Raw        json.RawMessage `json:"raw,omitempty"`
}

type SourceRef struct {
	Plugin     string `json:"plugin"`
	InstanceID string `json:"instance_id"`
	ExternalID string `json:"external_id"`
}

type RecordPage struct {
	Records    []Record `json:"records"`
	NextCursor *string  `json:"next_cursor"`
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

// Connect creates a client for a loopback HTTP endpoint or an HTTPS gateway.
func Connect(endpoint, token string) (*Client, error) {
	u, err := url.Parse(endpoint)
	if err == nil && u.Scheme == "https" {
		return NewRemoteClient(endpoint, token)
	}
	return NewClient(endpoint, token)
}

// NewClient creates a client for a numeric loopback HTTP endpoint.
func NewClient(endpoint, token string) (*Client, error) {
	u, err := url.Parse(endpoint)
	if err != nil || u.Scheme != "http" || !net.ParseIP(u.Hostname()).IsLoopback() ||
		u.User != nil || u.RawQuery != "" || u.Fragment != "" || (u.Path != "" && u.Path != "/") {
		return nil, fmt.Errorf("Bowero requires a loopback HTTP endpoint")
	}
	return newClient(u, token)
}

// NewRemoteClient creates a client for an HTTPS Bowero service origin.
func NewRemoteClient(endpoint, token string) (*Client, error) {
	u, err := url.Parse(endpoint)
	if err != nil || u.Scheme != "https" || u.Hostname() == "" || u.User != nil ||
		u.ForceQuery || u.RawQuery != "" || u.Fragment != "" ||
		(u.EscapedPath() != "" && u.EscapedPath() != "/") {
		return nil, fmt.Errorf("Bowero requires an HTTPS service origin")
	}
	return newClient(u, token)
}

func newClient(u *url.URL, token string) (*Client, error) {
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

// Records reads one committed page. An empty cursor or zero limit uses the server default.
func (c *Client) Records(ctx context.Context, cursor string, limit uint) (RecordPage, error) {
	query := url.Values{}
	if cursor != "" {
		query.Set("cursor", cursor)
	}
	if limit != 0 {
		query.Set("limit", strconv.FormatUint(uint64(limit), 10))
	}
	path := "/v1/records"
	if len(query) > 0 {
		path += "?" + query.Encode()
	}
	var page RecordPage
	err := c.request(ctx, http.MethodGet, path, &page)
	return page, err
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
	const maxResponse = 4 * 1024 * 1024
	reader := io.LimitReader(resp.Body, maxResponse+1)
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
