// Package incus is the gateway's client for the Incus REST API over its unix socket. The
// socket is root-equivalent on the host, so the client can only make the few calls the
// gateway needs: [Allowed] refuses everything else before anything is sent.
package incus

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"
)

// Kind says what went wrong with a call.
type Kind int

// The kinds of [Error].
const (
	Unreachable Kind = iota // the socket could not be reached or the connection failed
	API                     // Incus answered with an error, or an operation failed
	Timeout                 // Incus did not answer in time
	Forbidden               // the call is not one the gateway may make; nothing was sent
)

// Error is the error of every failed call.
type Error struct {
	Kind    Kind
	Message string
}

func (e *Error) Error() string { return e.Message }

// IsKind reports whether err is an [Error] of the given kind.
func IsKind(err error, kind Kind) bool {
	var e *Error
	return errors.As(err, &e) && e.Kind == kind
}

// Instance is what the gateway needs to know about the VM.
type Instance struct {
	Status   string // "Running", "Stopped", or another Incus status
	Stateful bool   // the instance has saved memory: starting it restores
	Pool     string // the storage pool its root disk is in; "" when Incus names none
	Memory   uint64 // its memory limit in bytes, which a sleep saves at most; 0 when it is not a size
}

// Pool is a storage pool as Incus describes it. What Space means depends on Driver: btrfs and
// dir answer with the file system's free blocks, zfs with the dataset's used and available,
// lvm with the thin pool's data (internal/pool makes one measure of them).
type Pool struct {
	Driver string // btrfs, zfs, lvm, dir, …
	Source string // config.source: for a pool in a file, the file's path
	Total  uint64 // bytes; 0 when Incus does not say
	Used   uint64
}

// Client talks to one Incus instance.
type Client struct {
	http     *http.Client
	instance string
	// Wait is how long to wait for a start or stop operation.
	Wait time.Duration
}

// New returns a client for the named instance over the unix socket at socketPath.
func New(socketPath, instance string) *Client {
	dialer := &net.Dialer{Timeout: 5 * time.Second}
	return &Client{
		instance: instance,
		Wait:     10 * time.Minute,
		http: &http.Client{Transport: &http.Transport{
			DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
				return dialer.DialContext(ctx, "unix", socketPath)
			},
			MaxIdleConns:    2,
			IdleConnTimeout: time.Minute,
		}},
	}
}

var (
	operationWait = regexp.MustCompile(`^/1\.0/operations/[0-9a-f-]{36}/wait$`)
	// A storage pool and how full it is, by a name that is one plain path segment.
	poolRead = regexp.MustCompile(`^/1\.0/storage-pools/[A-Za-z0-9][A-Za-z0-9._-]*(/resources)?$`)
)

// Allowed reports whether the client may send method to path for the named instance: reading
// the instance and its state, changing its state, waiting for an operation, and reading a
// storage pool and how full it is. Changing the instance itself is none of them: only
// [Client.Resize] does, with a body it has checked.
func Allowed(instance, method, path string) bool {
	base := "/1.0/instances/" + url.PathEscape(instance)
	switch method {
	case http.MethodGet:
		return path == base || path == base+"/state" || operationWait.MatchString(path) || poolRead.MatchString(path)
	case http.MethodPut:
		return path == base+"/state"
	}
	return false
}

// Get returns the instance's status and whether it has saved state.
func (c *Client) Get(ctx context.Context) (Instance, error) {
	base := "/1.0/instances/" + url.PathEscape(c.instance)
	var instance struct {
		Stateful bool              `json:"stateful"`
		Config   map[string]string `json:"expanded_config"`
		Devices  map[string]struct {
			Path string `json:"path"`
			Pool string `json:"pool"`
			Type string `json:"type"`
		} `json:"expanded_devices"`
	}
	var state struct {
		Status string `json:"status"`
	}
	if err := c.call(ctx, http.MethodGet, base, "", nil, 30*time.Second, &instance); err != nil {
		return Instance{}, err
	}
	if err := c.call(ctx, http.MethodGet, base+"/state", "", nil, 30*time.Second, &state); err != nil {
		return Instance{}, err
	}
	found := Instance{Status: state.Status, Stateful: instance.Stateful, Memory: Bytes(instance.Config["limits.memory"])}
	for _, device := range instance.Devices {
		if device.Type == "disk" && device.Path == "/" {
			found.Pool = device.Pool
		}
	}
	return found, nil
}

// Pool returns the named storage pool's driver, its source and its space.
func (c *Client) Pool(ctx context.Context, name string) (Pool, error) {
	base := "/1.0/storage-pools/" + name
	var pool struct {
		Driver string            `json:"driver"`
		Config map[string]string `json:"config"`
	}
	var resources struct {
		Space struct {
			Total uint64 `json:"total"`
			Used  uint64 `json:"used"`
		} `json:"space"`
	}
	if err := c.call(ctx, http.MethodGet, base, "", nil, 30*time.Second, &pool); err != nil {
		return Pool{}, err
	}
	if err := c.call(ctx, http.MethodGet, base+"/resources", "", nil, 30*time.Second, &resources); err != nil {
		return Pool{}, err
	}
	return Pool{Driver: pool.Driver, Source: pool.Config["source"], Total: resources.Space.Total, Used: resources.Space.Used}, nil
}

// Bytes reads a size as Incus writes one ("8GiB", "4096MiB", "2GB", "1073741824"). It is 0 for
// what is not a size, such as a percentage of the host's memory.
func Bytes(size string) uint64 {
	size = strings.TrimSpace(size)
	digits := 0
	for digits < len(size) && size[digits] >= '0' && size[digits] <= '9' {
		digits++
	}
	number, err := strconv.ParseUint(size[:digits], 10, 64)
	if err != nil {
		return 0
	}
	units := map[string]uint64{
		"": 1, "B": 1, "kB": 1e3, "MB": 1e6, "GB": 1e9, "TB": 1e12,
		"KiB": 1 << 10, "MiB": 1 << 20, "GiB": 1 << 30, "TiB": 1 << 40,
	}
	unit, ok := units[strings.TrimSpace(size[digits:])]
	if !ok || number > (1<<63)/unit {
		return 0
	}
	return number * unit
}

// Start starts the instance and waits for it. With restore, an instance with saved memory
// resumes where it was; without, it boots fresh and saved memory is thrown away. Incus
// restores only when asked to, so the request always says which it is.
// begun, when there is one, is called once Incus has taken the start on.
func (c *Client) Start(ctx context.Context, restore bool, begun func()) error {
	body := map[string]any{"action": "start", "timeout": -1, "stateful": restore}
	return c.changeState(ctx, body, begun)
}

// Stop stops the instance and waits for it. stateful saves its memory so the next start
// restores it. timeout is how long Incus waits for the guest, in seconds.
func (c *Client) Stop(ctx context.Context, stateful bool, timeout int) error {
	body := map[string]any{"action": "stop", "timeout": timeout}
	if stateful {
		body["stateful"] = true
	}
	return c.changeState(ctx, body, nil)
}

// Size is how large an instance is to be. Root is its root disk's device as a whole, with the
// size in it: Incus replaces a device, it does not merge one.
type Size struct {
	CPU      string            `json:"cpu"`
	Memory   string            `json:"memory"`
	RootName string            `json:"root_name"`
	Root     map[string]string `json:"root"`
}

var (
	cpuCount   = regexp.MustCompile(`^[1-9][0-9]{0,3}$`)
	memorySize = regexp.MustCompile(`^[1-9][0-9]{0,8}(GiB|MiB)$`)
)

// valid reports whether a size changes nothing but how large the instance is: the root disk
// stays a volume of a pool, and names nothing of the host.
func (s Size) valid() bool {
	for key := range s.Root {
		if key == "source" || strings.HasPrefix(key, "raw.") {
			return false
		}
	}
	return cpuCount.MatchString(s.CPU) && memorySize.MatchString(s.Memory) && s.RootName != "" &&
		s.Root["type"] == "disk" && s.Root["path"] == "/" && s.Root["pool"] != ""
}

// Resize gives the instance, which must be stopped with no memory saved, another size. It is the
// one change the client can make to the instance, and sends nothing but the size.
func (c *Client) Resize(ctx context.Context, size Size) error {
	if !size.valid() {
		return &Error{Forbidden, "incus: not a size: nothing was sent"}
	}
	body := map[string]any{
		"config":  map[string]string{"limits.cpu": size.CPU, "limits.memory": size.Memory},
		"devices": map[string]map[string]string{size.RootName: size.Root},
	}
	return c.send(ctx, http.MethodPatch, "/1.0/instances/"+url.PathEscape(c.instance), "", body, 2*time.Minute, nil)
}

type operation struct {
	ID         string `json:"id"`
	StatusCode int    `json:"status_code"`
	Status     string `json:"status"`
	Err        string `json:"err"`
}

func (c *Client) changeState(ctx context.Context, body map[string]any, begun func()) error {
	var started operation
	path := "/1.0/instances/" + url.PathEscape(c.instance) + "/state"
	if err := c.call(ctx, http.MethodPut, path, "", body, 30*time.Second, &started); err != nil {
		return err
	}
	if begun != nil {
		begun()
	}
	var finished operation
	wait := "/1.0/operations/" + started.ID + "/wait"
	query := fmt.Sprintf("timeout=%d", int(c.Wait.Seconds()))
	if err := c.call(ctx, http.MethodGet, wait, query, nil, c.Wait+10*time.Second, &finished); err != nil {
		return err
	}
	switch {
	case finished.Err != "":
		return &Error{API, "incus: " + finished.Err}
	case finished.StatusCode >= 400:
		return &Error{API, "incus: operation " + finished.Status}
	case finished.StatusCode != 200:
		return &Error{Timeout, "incus: operation still " + finished.Status}
	}
	return nil
}

// call sends one request and decodes the metadata of the response into out.
func (c *Client) call(ctx context.Context, method, path, query string, body any, timeout time.Duration, out any) error {
	if !Allowed(c.instance, method, path) {
		return &Error{Forbidden, fmt.Sprintf("incus: %s %s is not a call the gateway may make", method, path)}
	}
	return c.send(ctx, method, path, query, body, timeout, out)
}

// send is call past the list of what may be sent. A nil out drops the answer's metadata.
func (c *Client) send(ctx context.Context, method, path, query string, body any, timeout time.Duration, out any) error {
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	var payload []byte
	if body != nil {
		payload, _ = json.Marshal(body) //nolint:errchkjson // maps of strings, numbers and booleans
	}
	target := url.URL{Scheme: "http", Host: "incus", Path: path, RawQuery: query}
	req, err := http.NewRequestWithContext(ctx, method, target.String(), bytes.NewReader(payload))
	if err != nil {
		return &Error{Unreachable, "incus: " + err.Error()}
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := c.http.Do(req)
	if err != nil {
		if errors.Is(err, context.DeadlineExceeded) {
			return &Error{Timeout, "incus: timed out"}
		}
		var opErr *net.OpError
		if errors.As(err, &opErr) {
			err = opErr.Err // "connect: no such file or directory" without the socket path
		}
		return &Error{Unreachable, "incus: " + err.Error()}
	}
	defer resp.Body.Close() //nolint:errcheck // nothing to do about a failed close of a read body
	var envelope struct {
		Type     string          `json:"type"`
		Error    string          `json:"error"`
		Metadata json.RawMessage `json:"metadata"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&envelope); err != nil {
		if errors.Is(err, context.DeadlineExceeded) {
			return &Error{Timeout, "incus: timed out"}
		}
		return &Error{API, fmt.Sprintf("incus: bad response (%d)", resp.StatusCode)}
	}
	if envelope.Type == "error" || resp.StatusCode >= 400 {
		if envelope.Error == "" {
			envelope.Error = resp.Status
		}
		return &Error{API, "incus: " + envelope.Error}
	}
	if out == nil {
		return nil
	}
	if err := json.Unmarshal(envelope.Metadata, out); err != nil {
		return &Error{API, "incus: bad response metadata"}
	}
	return nil
}

// Close releases the client's idle connections.
func (c *Client) Close() { c.http.CloseIdleConnections() }
