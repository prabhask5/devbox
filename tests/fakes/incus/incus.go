// Package incusfake is an in-process Incus server for tests: it speaks the part of the Incus
// REST API devbox uses, over a unix socket, with instances whose state changes through
// asynchronous operations. Delays and failures can be injected, and every request is logged.
// The response shapes follow tests/fixtures/incus.
package incusfake

import (
	"context"
	"crypto/rand"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"
)

// Failure is a state change the server can be told to fail.
type Failure int

// The injectable failures.
const (
	FailStart        Failure = iota // every start
	FailRestore                     // a start that restores saved state; a fresh boot still works
	FailStop                        // every stop
	FailStatefulStop                // a stop that saves state; a clean stop still works
	FailResize                      // another size for an instance
)

// Request is one request the server received.
type Request struct {
	Method, Path, Query string
	Body                map[string]any // the decoded JSON body, nil without one
}

// Server is a fake Incus daemon.
type Server struct {
	socket string
	http   *http.Server

	mu         sync.Mutex
	listening  bool
	instances  map[string]*instance
	pools      map[string]*pool
	operations map[string]*operation
	requests   []Request
	failures   map[Failure]string
	startDelay time.Duration
	stopDelay  time.Duration
	stopHeld   <-chan struct{}
	onChange   func(name, action string, stateful bool) error
}

// pool is a storage pool: what GET /1.0/storage-pools/<name> and its resources answer.
type pool struct {
	driver, source string
	total, used    uint64
	silent         bool // resources fails, as for a pool whose driver cannot say
}

type instance struct {
	status   string
	stateful bool
	pool     string // the pool of its root disk; "" for an instance without one
	// size is what a resize gave it: CPUs, memory and the root disk's size; empty before one.
	size [3]string
	// discarded counts the starts that threw saved memory away.
	discarded int
}

type operation struct {
	id, description, instance string
	created                   time.Time
	done                      chan struct{}
	err                       string
}

var statusCodes = map[string]int{"Stopped": 102, "Running": 103, "Frozen": 110, "Error": 112, "Success": 200, "Failure": 400}

// Start serves on a new unix socket at socketPath.
func Start(socketPath string) (*Server, error) {
	s := &Server{
		socket:     socketPath,
		instances:  map[string]*instance{},
		pools:      map[string]*pool{},
		operations: map[string]*operation{},
		failures:   map[Failure]string{},
	}
	return s, s.Resume()
}

// Close stops the server and removes its socket.
func (s *Server) Close() {
	s.Pause()
}

// Pause stops serving and removes the socket, as when the Incus daemon is down.
func (s *Server) Pause() {
	s.mu.Lock()
	wasListening, server := s.listening, s.http
	s.listening = false
	s.mu.Unlock()
	if wasListening {
		_ = server.Close()
		_ = os.Remove(s.socket)
	}
}

// Resume serves again after [Server.Pause].
func (s *Server) Resume() error {
	listener, err := net.Listen("unix", s.socket)
	if err != nil {
		return err
	}
	s.mu.Lock()
	s.listening = true
	s.http = &http.Server{Handler: http.HandlerFunc(s.serve), ReadHeaderTimeout: 10 * time.Second}
	server := s.http
	s.mu.Unlock()
	go server.Serve(listener) // returns when the server is closed
	return nil
}

// SetInstance creates or replaces an instance. status is an Incus status such as "Running" or
// "Stopped"; stateful means it has saved memory.
func (s *Server) SetInstance(name, status string, stateful bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	next := &instance{status: status, stateful: stateful}
	if old := s.instances[name]; old != nil {
		next.pool = old.pool
	}
	s.instances[name] = next
}

// SetPool creates or replaces a storage pool with total bytes of which used are in use, and
// puts the root disk of every instance in it. driver is Incus's ("btrfs", "zfs", "lvm",
// "dir"); source is the pool's config.source, the path of its file for a pool in a file.
func (s *Server) SetPool(name, driver, source string, total, used uint64) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.pools[name] = &pool{driver: driver, source: source, total: total, used: used}
	for _, i := range s.instances {
		i.pool = name
	}
}

// SilencePool makes the pool's resources fail, as Incus does for a pool it cannot measure.
func (s *Server) SilencePool(name string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if p := s.pools[name]; p != nil {
		p.silent = true
	}
}

// Discarded returns how many times the saved memory of an instance was thrown away by a start
// that did not ask for it to be restored.
func (s *Server) Discarded(name string) int {
	s.mu.Lock()
	defer s.mu.Unlock()
	if i := s.instances[name]; i != nil {
		return i.discarded
	}
	return 0
}

// Instance returns an instance's status and whether it has saved memory.
func (s *Server) Instance(name string) (status string, stateful bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if i := s.instances[name]; i != nil {
		return i.status, i.stateful
	}
	return "", false
}

// Fail makes the given kind of state change fail with message until message is "".
func (s *Server) Fail(what Failure, message string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.failures[what] = message
}

// SetDelays sets how long start and stop operations take.
func (s *Server) SetDelays(start, stop time.Duration) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.startDelay, s.stopDelay = start, stop
}

// HoldStops keeps every stop that begins from now on under way until released is closed: a save as
// long as the test needs, on a machine of any speed.
func (s *Server) HoldStops(released <-chan struct{}) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.stopHeld = released
}

// Requests returns every request received so far.
func (s *Server) Requests() []Request {
	s.mu.Lock()
	defer s.mu.Unlock()
	return append([]Request(nil), s.requests...)
}

// ForgetRequests empties the request log.
func (s *Server) ForgetRequests() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.requests = nil
}

// StateChanges returns the bodies of the state-change requests received so far.
func (s *Server) StateChanges() []map[string]any {
	var bodies []map[string]any
	for _, r := range s.Requests() {
		if r.Method == http.MethodPut && strings.HasSuffix(r.Path, "/state") {
			bodies = append(bodies, r.Body)
		}
	}
	return bodies
}

func (s *Server) serve(w http.ResponseWriter, r *http.Request) {
	var body map[string]any
	if r.Body != nil {
		_ = json.NewDecoder(r.Body).Decode(&body)
	}
	s.mu.Lock()
	s.requests = append(s.requests, Request{r.Method, r.URL.Path, r.URL.RawQuery, body})
	s.mu.Unlock()

	parts := strings.Split(strings.Trim(r.URL.Path, "/"), "/")
	switch {
	case len(parts) == 3 && parts[0] == "1.0" && parts[1] == "instances" && r.Method == http.MethodGet:
		s.getInstance(w, parts[2])
	case len(parts) == 3 && parts[1] == "instances" && r.Method == http.MethodPatch:
		s.resize(w, parts[2], body)
	case len(parts) == 4 && parts[1] == "instances" && parts[3] == "state" && r.Method == http.MethodGet:
		s.getState(w, parts[2])
	case len(parts) == 4 && parts[1] == "instances" && parts[3] == "state" && r.Method == http.MethodPut:
		s.putState(w, parts[2], body)
	case len(parts) >= 3 && len(parts) <= 4 && parts[1] == "storage-pools" && r.Method == http.MethodGet:
		s.getPool(w, parts[2], len(parts) == 4 && parts[3] == "resources", len(parts) == 4)
	case len(parts) == 4 && parts[1] == "operations" && parts[3] == "wait" && r.Method == http.MethodGet:
		s.waitOperation(r.Context(), w, parts[2], r.URL.Query().Get("timeout"))
	default:
		respondError(w, http.StatusNotFound, "not found")
	}
}

// Size returns what the last resize gave an instance: CPUs, memory and the root disk's size.
func (s *Server) Size(name string) (cpu, memory, disk string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if i := s.instances[name]; i != nil {
		return i.size[0], i.size[1], i.size[2]
	}
	return "", "", ""
}

// resize answers a PATCH of an instance's size. As Incus does, it refuses more memory for an
// instance that runs.
func (s *Server) resize(w http.ResponseWriter, name string, body map[string]any) {
	s.mu.Lock()
	defer s.mu.Unlock()
	i := s.instances[name]
	if i == nil {
		respondError(w, http.StatusNotFound, notFound(name))
		return
	}
	if message := s.failures[FailResize]; message != "" {
		respondError(w, http.StatusBadRequest, message)
		return
	}
	if i.status != "Stopped" || i.stateful {
		respondError(w, http.StatusBadRequest, "Cannot increase memory size beyond boot time size when VM is running")
		return
	}
	config, _ := body["config"].(map[string]any)
	devices, _ := body["devices"].(map[string]any)
	root, _ := devices["root"].(map[string]any)
	i.size = [3]string{fmt.Sprint(config["limits.cpu"]), fmt.Sprint(config["limits.memory"]), fmt.Sprint(root["size"])}
	respondSync(w, map[string]any{})
}

func (s *Server) getInstance(w http.ResponseWriter, name string) {
	s.mu.Lock()
	i := s.instances[name]
	var metadata map[string]any
	if i != nil {
		devices := map[string]any{}
		if i.pool != "" {
			devices["root"] = map[string]any{"path": "/", "pool": i.pool, "type": "disk"}
		}
		metadata = map[string]any{
			"architecture": "x86_64", "config": map[string]any{"limits.cpu": "3", "limits.memory": "8GiB"},
			"created_at": "2026-01-02T03:04:05.000000000Z", "description": "", "devices": map[string]any{}, "ephemeral": false,
			"expanded_config": map[string]any{"limits.cpu": "3", "limits.memory": "8GiB"}, "expanded_devices": devices,
			"last_used_at": "2026-01-02T03:04:05.000000000Z", "location": "none", "name": name, "profiles": []string{"default"},
			"project": "default", "stateful": i.stateful, "status": i.status, "status_code": statusCodes[i.status], "type": "virtual-machine",
		}
	}
	s.mu.Unlock()
	if metadata == nil {
		respondError(w, http.StatusNotFound, notFound(name))
		return
	}
	respondSync(w, metadata)
}

// getPool answers for a pool and for its resources, in the shapes of
// tests/fixtures/incus/pool.json and pool-resources.json.
func (s *Server) getPool(w http.ResponseWriter, name string, resources, deeper bool) {
	s.mu.Lock()
	p := s.pools[name]
	var found pool
	if p != nil {
		found = *p
	}
	s.mu.Unlock()
	switch {
	case p == nil || deeper && !resources:
		respondError(w, http.StatusNotFound, "Storage pool not found")
	case resources && found.silent:
		respondError(w, http.StatusInternalServerError, "Failed to get the storage pool's resources: not supported")
	case resources:
		respondSync(w, map[string]any{
			"space":  map[string]any{"used": found.used, "total": found.total},
			"inodes": map[string]any{"used": 0, "total": 0},
		})
	default:
		config := map[string]any{}
		if found.source != "" {
			config["source"] = found.source
		}
		respondSync(w, map[string]any{
			"config": config, "description": "", "name": name, "driver": found.driver,
			"used_by": []string{}, "status": "Created", "locations": []string{"none"},
		})
	}
}

func (s *Server) getState(w http.ResponseWriter, name string) {
	s.mu.Lock()
	i := s.instances[name]
	var metadata map[string]any
	if i != nil {
		pid, processes, started := 0, 0, "0001-01-01T00:00:00Z"
		var network, disk, osInfo any = nil, map[string]any{}, nil
		if i.status == "Running" {
			osInfo = map[string]any{"os": "Ubuntu", "os_version": "26.04", "kernel_version": "7.0.0-43-generic", "hostname": name, "fqdn": "localhost"}
			pid, processes, started = 4242, 37, "2026-01-02T03:04:05.000000000Z"
			disk = map[string]any{"root": map[string]any{"total": 0, "usage": 0}}
			network = map[string]any{"eth0": map[string]any{
				"addresses": []any{map[string]any{"address": "10.77.0.10", "family": "inet", "netmask": "24", "scope": "global"}},
				"counters":  map[string]any{"bytes_received": 0, "bytes_sent": 0, "packets_received": 0, "packets_sent": 0},
				"host_name": "tap00000000", "hwaddr": "00:16:3e:00:00:01", "mtu": 1500, "state": "up", "type": "broadcast",
			}}
		}
		metadata = map[string]any{
			"cpu": map[string]any{"usage": 0, "allocated_time": 0}, "disk": disk,
			"memory":  map[string]any{"usage": 0, "usage_peak": 0, "total": 0, "swap_usage": 0, "swap_usage_peak": 0},
			"network": network, "pid": pid, "processes": processes, "started_at": started,
			"status": i.status, "status_code": statusCodes[i.status], "os_info": osInfo,
		}
	}
	s.mu.Unlock()
	if metadata == nil {
		respondError(w, http.StatusNotFound, notFound(name))
		return
	}
	respondSync(w, metadata)
}

func (s *Server) putState(w http.ResponseWriter, name string, body map[string]any) {
	action, _ := body["action"].(string)
	s.mu.Lock()
	i := s.instances[name]
	switch {
	case i == nil:
		s.mu.Unlock()
		respondError(w, http.StatusNotFound, notFound(name))
		return
	case action != "start" && action != "stop":
		s.mu.Unlock()
		respondError(w, http.StatusBadRequest, fmt.Sprintf("Unknown action %q", action))
		return
	}
	op := &operation{id: uuid(), instance: name, created: time.Now(), done: make(chan struct{})}
	op.description = map[string]string{"start": "Starting instance", "stop": "Stopping instance"}[action]
	s.operations[op.id] = op
	delay, held := s.startDelay, (<-chan struct{})(nil)
	if action == "stop" {
		delay, held = s.stopDelay, s.stopHeld
	}
	created := op.metadata()
	s.mu.Unlock()

	go func() {
		time.Sleep(delay)
		if held != nil {
			<-held
		}
		s.mu.Lock()
		op.err = s.apply(i, action, body)
		change, failed := s.onChange, op.err != ""
		s.mu.Unlock()
		if change != nil && !failed {
			// The operation ends when the change does: a start is not over until the machine
			// behind it runs.
			stateful, _ := body["stateful"].(bool)
			if err := change(op.instance, action, stateful); err != nil {
				s.mu.Lock()
				op.err = err.Error()
				s.mu.Unlock()
			}
		}
		close(op.done)
	}()
	w.Header().Set("Location", "/1.0/operations/"+op.id)
	respond(w, http.StatusAccepted, map[string]any{
		"type": "async", "status": "Operation created", "status_code": 100, "operation": "/1.0/operations/" + op.id,
		"error_code": 0, "error": "", "metadata": created,
	})
}

// notFound is what Incus says of an instance that is not there.
func notFound(name string) string {
	return fmt.Sprintf("Failed to fetch instance %q in project \"default\": Instance not found", name)
}

// OnChange runs change after every start and stop that succeeds, before its operation ends:
// the container tests pause and unpause a container there. An error fails the operation with
// its message.
func (s *Server) OnChange(change func(name, action string, stateful bool) error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.onChange = change
}

// apply performs a state change and returns the operation's error. The caller holds s.mu.
func (s *Server) apply(i *instance, action string, body map[string]any) string {
	stateful, hasStateful := body["stateful"].(bool)
	switch action {
	case "start":
		// As Incus does: saved memory is restored only when the start asks for it; any other
		// start throws it away and boots.
		restoring := i.stateful && hasStateful && stateful
		if i.stateful && !restoring {
			i.discarded++
		}
		switch {
		case i.status == "Running":
			return "The instance is already running"
		case s.failures[FailStart] != "":
			return s.failures[FailStart]
		case restoring && s.failures[FailRestore] != "":
			return s.failures[FailRestore]
		}
		i.status, i.stateful = "Running", false
	case "stop":
		switch {
		case i.status != "Running":
			return "The instance is already stopped"
		case s.failures[FailStop] != "":
			return s.failures[FailStop]
		case stateful && s.failures[FailStatefulStop] != "":
			return s.failures[FailStatefulStop]
		}
		i.status, i.stateful = "Stopped", stateful
	}
	return ""
}

func (s *Server) waitOperation(ctx context.Context, w http.ResponseWriter, id, timeout string) {
	s.mu.Lock()
	op := s.operations[id]
	s.mu.Unlock()
	if op == nil {
		respondError(w, http.StatusNotFound, "Operation not found")
		return
	}
	seconds, err := strconv.Atoi(timeout)
	if err != nil || seconds < 0 {
		seconds = 3600
	}
	select {
	case <-op.done:
	case <-time.After(time.Duration(seconds) * time.Second):
	case <-ctx.Done():
		return
	}
	s.mu.Lock()
	metadata := op.metadata()
	s.mu.Unlock()
	respondSync(w, metadata)
}

func (op *operation) metadata() map[string]any {
	status := "Running"
	select {
	case <-op.done:
		status = "Success"
		if op.err != "" {
			status = "Failure"
		}
	default:
	}
	stamp := op.created.UTC().Format(time.RFC3339Nano)
	return map[string]any{
		"id": op.id, "class": "task", "description": op.description, "created_at": stamp, "updated_at": stamp,
		"status": status, "status_code": statusCodes[status], "resources": map[string]any{"instances": []string{"/1.0/instances/" + op.instance}},
		"metadata": nil, "may_cancel": false, "err": op.err, "location": "none",
	}
}

func respond(w http.ResponseWriter, code int, body map[string]any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(code)
	_ = json.NewEncoder(w).Encode(body)
}

func respondSync(w http.ResponseWriter, metadata map[string]any) {
	respond(w, http.StatusOK, map[string]any{
		"type": "sync", "status": "Success", "status_code": 200, "operation": "", "error_code": 0, "error": "", "metadata": metadata,
	})
}

func respondError(w http.ResponseWriter, code int, message string) {
	respond(w, code, map[string]any{
		"type": "error", "status": "", "status_code": 0, "operation": "", "error_code": code, "error": message, "metadata": nil,
	})
}

func uuid() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	b[6], b[8] = b[6]&0x0f|0x40, b[8]&0x3f|0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:16])
}

// StartT serves on a socket in a new temporary directory and stops when the test ends. The
// directory is created with a short name because unix socket paths are limited to about 100
// bytes.
func StartT(t testing.TB) *Server {
	t.Helper()
	dir, err := os.MkdirTemp("", "dbx-")
	if err != nil {
		t.Fatal(err)
	}
	s, err := Start(filepath.Join(dir, "incus.sock"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		s.Close()
		_ = os.RemoveAll(dir)
	})
	return s
}

// Socket returns the path of the server's unix socket.
func (s *Server) Socket() string { return s.socket }
