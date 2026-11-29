package main

import (
	"crypto/sha256"
	"crypto/subtle"
	"crypto/tls"
	"encoding/json"
	"errors"
	"flag"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"
)

type gateway struct {
	origin       string
	runtimeToken string
	read         [sha256.Size]byte
	operator     [sha256.Size]byte
	records      [sha256.Size]byte
	hasRecords   bool
	client       *http.Client
}

func newGateway(origin, runtimeToken, readToken, operatorToken, recordsToken string) (*gateway, error) {
	u, err := url.Parse(origin)
	if err != nil || u.Scheme != "http" || !net.ParseIP(u.Hostname()).IsLoopback() ||
		u.User != nil || u.ForceQuery || u.RawQuery != "" || u.Fragment != "" ||
		(u.EscapedPath() != "" && u.EscapedPath() != "/") {
		return nil, errors.New("Runtime origin must be loopback HTTP")
	}
	tokens := []string{runtimeToken, readToken, operatorToken}
	if recordsToken != "" {
		tokens = append(tokens, recordsToken)
	}
	seen := map[string]bool{}
	for _, token := range tokens {
		if token == "" || strings.IndexFunc(token, func(r rune) bool { return r <= ' ' || r >= 127 }) >= 0 || seen[token] {
			return nil, errors.New("tokens must be distinct and use nonempty printable ASCII without spaces")
		}
		seen[token] = true
	}
	transport := http.DefaultTransport.(*http.Transport).Clone()
	transport.Proxy = nil
	return &gateway{
		origin: strings.TrimSuffix(u.String(), "/"), runtimeToken: runtimeToken,
		read: sha256.Sum256([]byte(readToken)), operator: sha256.Sum256([]byte(operatorToken)),
		records: sha256.Sum256([]byte(recordsToken)), hasRecords: recordsToken != "",
		client: &http.Client{
			Transport: transport, Timeout: 8 * time.Second,
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		},
	}, nil
}

func (g *gateway) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	status := r.Method == http.MethodGet && r.URL.Path == "/v1/status"
	operate := r.Method == http.MethodPost &&
		(r.URL.Path == "/v1/pipeline/start" || r.URL.Path == "/v1/pipeline/stop")
	records := g.hasRecords && r.Method == http.MethodGet && r.URL.Path == "/v1/records"
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	if (!status && !operate && !records) || r.URL.RawPath != "" ||
		(!records && (r.URL.ForceQuery || r.URL.RawQuery != "")) || len(r.URL.RawQuery) > 256 {
		replyError(w, http.StatusNotFound, "not_found", "Unknown operation")
		return
	}

	auth := r.Header.Values("Authorization")
	var token string
	if len(auth) == 1 && strings.HasPrefix(auth[0], "Bearer ") {
		token = strings.TrimPrefix(auth[0], "Bearer ")
	}
	hash := sha256.Sum256([]byte(token))
	read := subtle.ConstantTimeCompare(hash[:], g.read[:]) == 1
	operator := subtle.ConstantTimeCompare(hash[:], g.operator[:]) == 1
	readRecords := subtle.ConstantTimeCompare(hash[:], g.records[:]) == 1 && g.hasRecords
	if !read && !operator && !readRecords {
		w.Header().Set("WWW-Authenticate", "Bearer")
		replyError(w, http.StatusUnauthorized, "unauthorized", "Missing or invalid service token")
		return
	}
	if (operate && !operator) || (records && !readRecords) || (status && !read && !operator) {
		replyError(w, http.StatusForbidden, "forbidden", "Token does not permit this operation")
		return
	}

	upstream, err := http.NewRequestWithContext(r.Context(), r.Method, g.origin+r.URL.Path, nil)
	if err != nil {
		replyError(w, http.StatusBadGateway, "runtime_unavailable", "Runtime request failed")
		return
	}
	upstream.URL.RawQuery = r.URL.RawQuery
	upstream.Header.Set("Authorization", "Bearer "+g.runtimeToken)
	upstream.Header.Set("Accept", "application/json")
	response, err := g.client.Do(upstream)
	if err != nil {
		replyError(w, http.StatusBadGateway, "runtime_unavailable", "Could not reach the Runtime")
		return
	}
	defer response.Body.Close()
	const maxResponse = 4 * 1024 * 1024
	body, err := io.ReadAll(io.LimitReader(response.Body, maxResponse+1))
	if err != nil || len(body) > maxResponse || !json.Valid(body) ||
		response.StatusCode < 200 || (response.StatusCode >= 300 && response.StatusCode < 400) {
		replyError(w, http.StatusBadGateway, "invalid_runtime_response", "Invalid Runtime response")
		return
	}
	w.WriteHeader(response.StatusCode)
	_, _ = w.Write(body)
}

func replyError(w http.ResponseWriter, status int, code, message string) {
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(map[string]string{"code": code, "message": message})
}

func main() {
	listen := flag.String("listen", ":8443", "HTTPS listen address")
	runtime := flag.String("runtime", "http://127.0.0.1:7788", "local Runtime origin")
	cert := flag.String("cert", "", "TLS certificate chain file")
	key := flag.String("key", "", "TLS private key file")
	flag.Parse()
	if *cert == "" || *key == "" {
		log.Fatal("TLS certificate and private key are required")
	}
	handler, err := newGateway(*runtime, os.Getenv("BOWERO_CONTROL_TOKEN"),
		os.Getenv("BOWERO_REMOTE_STATUS_TOKEN"), os.Getenv("BOWERO_REMOTE_OPERATOR_TOKEN"),
		os.Getenv("BOWERO_REMOTE_RECORDS_TOKEN"))
	if err != nil {
		log.Fatal(err)
	}
	server := &http.Server{
		Addr: *listen, Handler: handler, TLSConfig: &tls.Config{MinVersion: tls.VersionTLS12},
		ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 10 * time.Second,
		WriteTimeout: 15 * time.Second, IdleTimeout: 30 * time.Second, MaxHeaderBytes: 16 * 1024,
	}
	log.Fatal(server.ListenAndServeTLS(*cert, *key))
}
