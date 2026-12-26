package gateway

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"regexp"
	"strconv"
	"strings"
	"time"

	"golang.org/x/crypto/ssh"
)

// What the gateway runs in the VM, over its own SSH connection as the VM user. Each
// command's output is held to the fixtures in tests/fixtures/contracts, which the Rust tests
// hold `devbox` to.
const (
	// vmDevbox is the devbox command in the VM, relative to the user's home, where a command
	// run over SSH starts: a non-login shell does not have ~/.local/bin on its PATH.
	vmDevbox   = ".local/bin/devbox"
	vmBusy     = vmDevbox + " busy --json"
	vmAwake    = vmDevbox + " awake "
	vmMaintain = vmDevbox + " maintain --json"
	// vmNudge waits in the VM for whatever there asks the gateway for something; vmAnswer tells
	// `devbox sleep` in the VM what became of its request (crates/devbox-cli/src/nudge.rs).
	vmNudge  = vmDevbox + " nudge --wait "
	vmAnswer = vmDevbox + " nudge --answer"
	// vmTell writes the gateway's notice, on its stdin, on every terminal in the VM: the sleep's
	// warning, that it was kept awake, that its memory is being saved.
	vmTell = vmDevbox + " nudge --tell"
	// vmTighten asks the VM to hold what its sessions share to half its limits: the pool is
	// nearly full. Its output is for the log only.
	vmTighten = vmDevbox + " clean --auto --tight"
	vmRex     = "rex server status"
)

// vmReleases is where the VM keeps its releases of devbox, relative to the user's home;
// `current` there is the one ~/.local/bin/devbox runs.
const vmReleases = ".local/lib/devbox"

// releaseName is what a release's directory may be called: a tag such as v1.1.0.
var releaseName = regexp.MustCompile(`^v[0-9][0-9A-Za-z.+-]*$`)

// vmWrongRelease is what vmHasRelease exits with when the file under the release's name is not
// the release's: its checksum, which the command printed, is another.
const vmWrongRelease = 5

// vmHasRelease makes the VM's release tag current, if the VM has it: a devbox there whose
// SHA-256 is sum, the host release's. That a file is there says nothing of what it is: another
// release's file under this one's name would never be replaced by a wake.
func vmHasRelease(tag, sum string) string {
	return fmt.Sprintf(`f=%[1]s/releases/%[2]s/devbox; test -x "$f" || exit 4; s=$(sha256sum "$f") || exit 4; s=${s%%%% *}; [ "$s" = %[3]s ] || { echo "$s"; exit %[4]d; }; ln -sfn releases/%[2]s %[1]s/current`, vmReleases, tag, sum, vmWrongRelease)
}

// vmInstallRelease puts the devbox command it reads into the VM as release tag, and makes it
// current: written beside the old one and moved into place, so it is never half a file.
func vmInstallRelease(tag string) string {
	return fmt.Sprintf(`d=%[1]s/releases/%[2]s && mkdir -p "$d" && cat >"$d/.devbox.new" && chmod 755 "$d/.devbox.new" && mv -f "$d/.devbox.new" "$d/devbox" && ln -sfn releases/%[2]s %[1]s/current`, vmReleases, tag)
}

// vmSetClock sets the VM's clock to the host's time, through the one program its user may run
// as root for it (install.sh).
func vmSetClock(now time.Time) string {
	return "sudo -n /usr/local/sbin/devbox-set-clock " + strconv.FormatInt(now.Unix(), 10)
}

// vmWake is `devbox wake` with the host's time, which a restored VM's clock lags behind.
func vmWake(now time.Time) string {
	return vmDevbox + " wake --json --now " + strconv.FormatInt(now.Unix(), 10)
}

// errNoVMSSH is returned when the gateway has no SSH keys to log in to the VM with.
var errNoVMSSH = errors.New("the gateway's SSH keys are not available")

// vmError is a command in the VM that ran and failed.
type vmError struct {
	command string
	code    int
	stderr  string
}

func (e *vmError) Error() string {
	detail := strings.TrimSpace(e.stderr)
	if i := strings.LastIndexByte(detail, '\n'); i >= 0 {
		detail = detail[i+1:]
	}
	if detail == "" {
		return fmt.Sprintf("%s exited with %d", e.command, e.code)
	}
	return fmt.Sprintf("%s exited with %d: %s", e.command, e.code, detail)
}

// runInVM runs command in the VM and calls line with each line of its output as it comes. It
// returns when the command ends, or when ctx ends, which closes the connection.
func (g *Gateway) runInVM(ctx context.Context, command string, line func([]byte)) error {
	return g.runInVMWith(ctx, command, nil, line)
}

// runInVMWith is runInVM with stdin as the command's input.
func (g *Gateway) runInVMWith(ctx context.Context, command string, stdin io.Reader, line func([]byte)) error {
	sshd := g.sshd.Load()
	if sshd == nil {
		return errNoVMSSH
	}
	conn, channels, requests, err := sshd.dialVM(ctx)
	if err != nil {
		return err
	}
	client := ssh.NewClient(conn, channels, requests)
	defer client.Close() //nolint:errcheck // the command's result is what matters
	stop := context.AfterFunc(ctx, func() { _ = client.Close() })
	defer stop()

	session, err := client.NewSession()
	if err != nil {
		return fmt.Errorf("no session in the devbox: %w", err)
	}
	stdout, err := session.StdoutPipe()
	if err != nil {
		return err
	}
	var stderr bytes.Buffer
	session.Stderr = &limitedWriter{&stderr, 64 << 10}
	session.Stdin = stdin
	if err := session.Start(command); err != nil {
		return fmt.Errorf("%s did not start in the devbox: %w", command, err)
	}
	lines := bufio.NewScanner(stdout)
	lines.Buffer(make([]byte, 64<<10), 1<<20)
	for lines.Scan() {
		if line != nil {
			line(lines.Bytes())
		}
	}
	_, _ = io.Copy(io.Discard, stdout)
	err = session.Wait()
	var exit *ssh.ExitError
	switch {
	case err == nil:
		return nil
	case errors.As(err, &exit):
		return &vmError{command: command, code: exit.ExitStatus(), stderr: stderr.String()}
	case ctx.Err() != nil:
		return ctx.Err()
	}
	return fmt.Errorf("%s: %w", command, err)
}

// limitedWriter keeps the first n bytes written to it and drops the rest.
type limitedWriter struct {
	w io.Writer
	n int
}

func (l *limitedWriter) Write(p []byte) (int, error) {
	if l.n > 0 {
		keep := p[:min(len(p), l.n)]
		l.n -= len(keep)
		_, _ = l.w.Write(keep)
	}
	return len(p), nil
}

// BusyReport is one line of `devbox busy --json`.
type BusyReport struct {
	Alerts *AwakeAlerts `json:"alerts"` // nil from a devbox older than this gateway
	Busy   bool         `json:"busy"`
	// The VM's own disk (`/`): its size and free bytes; nil from a devbox older than this gateway.
	Disk     *VMDisk   `json:"disk,omitempty"`
	IdleSecs int64     `json:"idle_secs"`
	Programs []Program `json:"programs"` // nil from a devbox older than this gateway
	// Problems the VM reports about itself while it runs: a session cleanup that failed, disk use
	// that grew outside it, repositories that have not synced for a day. Health while it runs.
	Problems []string `json:"problems,omitempty"`
	// Notices are what the VM has for the user's phone, of the last quarter of an hour; each is
	// pushed once.
	Notices []VMNotice   `json:"notices,omitempty"`
	Reasons []BusyReason `json:"reasons"`
	// A closed terminal's programs that stop at a time, and those stopped in the last day.
	Leftovers        []Leftover `json:"leftovers,omitempty"`
	LeftoversStopped []Leftover `json:"leftovers_stopped,omitempty"`
	// A sleep `devbox sleep` in the VM asked for; absent when none.
	SleepRequest *SleepRequest `json:"sleep_request,omitempty"`
	// A key typed in a terminal of the VM since the gateway's warning; absent when none.
	Typed *Typed `json:"typed,omitempty"`
	V     int    `json:"v"`
}

// VMNotice is one push the VM asks for.
type VMNotice struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	Text  string `json:"text"`
}

// Typed is a key in a terminal of the VM while a warning is said, as the VM saw it by the
// terminal's input time: the gateway sees no key of a terminal it does not relay as a pty (Rex's,
// the editor's, Mosh's).
type Typed struct {
	Terminal string `json:"terminal"` // pts/3
	Of       string `json:"of"`       // rex, editor or terminal
}

// String is the activity's name: "typing in a Rex terminal (pts/3)".
func (t Typed) String() string {
	switch t.Of {
	case "rex":
		return "typing in a Rex terminal (" + t.Terminal + ")"
	case "editor":
		return "typing in a terminal of the editor (" + t.Terminal + ")"
	}
	return "typing in a terminal of the devbox (" + t.Terminal + ")"
}

// VMDisk is the VM's own disk, in bytes.
type VMDisk struct {
	Total int64 `json:"total"`
	Free  int64 `json:"free"`
}

// percent is how full the disk is, rounded up, as `devbox_core::sessions::percent_used`.
func (d VMDisk) percent() int64 {
	if d.Total <= 0 {
		return 100
	}
	used := max(0, d.Total-d.Free)
	return (used*100 + d.Total - 1) / d.Total
}

// AwakeAlerts says when the user wants to hear that leftovers keep the VM awake: after how
// long (0: never), and how often again.
type AwakeAlerts struct {
	AfterSecs int64 `json:"after_secs"`
	AgainSecs int64 `json:"again_secs"`
}

// Program is something that keeps the VM awake and can be stopped: a program started from a
// terminal, with everything it started.
type Program struct {
	AgeSecs     int64    `json:"age_secs"`
	Agent       bool     `json:"agent"`
	BesideAgent bool     `json:"beside_agent"` // an agent runs in the same terminal
	Dir         string   `json:"dir"`
	Doing       string   `json:"doing"` // for an agent at work: what it runs, like "cargo test"
	ID          string   `json:"id"`    // "<pid>-<start>": never another program's
	Kept        bool     `json:"kept"`
	KeepsAwake  *bool    `json:"keeps_awake"` // nil from a devbox older than this gateway: it does
	Name        string   `json:"name"`
	PID         int      `json:"pid"`
	Processes   int      `json:"processes"`
	QuietSecs   *int64   `json:"quiet_secs"` // for an agent: how long it has shown nothing
	RSSKB       int64    `json:"rss_kb"`
	Started     []string `json:"started"` // for an agent waiting: what it started that runs on
	State       string   `json:"state"`   // for an agent: "working" or "waiting"; "" from an older devbox
	Terminal    string   `json:"terminal"`
	Why         string   `json:"why"` // for an agent: why it is at work or waits, as `devbox busy` saw it
}

// working reports whether the program is an agent that is not waiting for its owner.
func (p Program) working(quiet time.Duration) bool {
	if p.State != "" {
		return p.Agent && p.State == "working"
	}
	return p.Agent && (p.QuietSecs == nil || time.Duration(*p.QuietSecs)*time.Second < quiet)
}

// keepsAwake reports whether the program keeps the VM awake: all do but an agent waiting for
// its owner with nothing of its own running.
func (p Program) keepsAwake() bool {
	return p.KeepsAwake == nil || *p.KeepsAwake
}

// BusyReason is something that keeps the VM awake.
type BusyReason struct {
	Comm string  `json:"comm"`
	Kind string  `json:"kind"` // terminal, background, process or load
	PID  *int    `json:"pid"`
	TTY  *string `json:"tty"`
}

// String is how health and the status page name it: "claude on pts/3".
func (r BusyReason) String() string {
	if r.TTY != nil {
		return r.Comm + " on " + *r.TTY
	}
	return r.Comm
}

// ParseBusy reads the output of `devbox busy --json`.
func ParseBusy(data []byte) (*BusyReport, error) {
	var report BusyReport
	if err := json.Unmarshal(data, &report); err != nil {
		return nil, fmt.Errorf("devbox busy: %w", err)
	}
	if report.V != 1 {
		return nil, fmt.Errorf("devbox busy: version %d is not supported", report.V)
	}
	return &report, nil
}

// WakeLine is one line of `devbox wake --json`: the clock, then the lines of the sync (or a
// "joined" line and the results of the sync already running), then the result.
type WakeLine struct {
	Type string `json:"type"` // clock, joined, start, begin, repo, done or result
	V    int    `json:"v"`

	DriftMs *int64 `json:"drift_ms,omitempty"` // clock
	Fixed   bool   `json:"fixed,omitempty"`    // clock
	Error   string `json:"error,omitempty"`    // clock

	Total  int        `json:"total,omitempty"`  // start
	Name   string     `json:"name,omitempty"`   // begin, repo
	Status SyncStatus `json:"status,omitempty"` // repo
	Detail string     `json:"detail,omitempty"` // repo
	// Since devbox 2: the repositories in the order they are synced (start), how far a fetch is
	// (progress), and how many commits came (repo).
	Names   []string `json:"names,omitempty"`
	Part    float64  `json:"part,omitempty"`
	Commits int      `json:"commits,omitempty"`

	OK     bool  `json:"ok,omitempty"`      // result
	TookMs int64 `json:"took_ms,omitempty"` // result
}

// ParseWakeLine reads one line of `devbox wake --json`.
func ParseWakeLine(data []byte) (*WakeLine, error) {
	var line WakeLine
	if err := json.Unmarshal(data, &line); err != nil {
		return nil, fmt.Errorf("devbox wake: %w", err)
	}
	if line.V != 1 || line.Type == "" {
		return nil, fmt.Errorf("devbox wake: not a version 1 line: %s", data)
	}
	return &line, nil
}
