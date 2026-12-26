package devrexd

import (
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// load is what devbox is busy with.
type load struct {
	mu      sync.Mutex
	wanted  time.Time // when a page last asked
	busy    busy
	busyAt  time.Time
	cpu     float64
	last    [2]uint64 // the processors' time: idle and all
	history []reading
}

type reading struct {
	at     time.Time
	memory int64
}

// busy is what `devbox busy --json` says.
type busy struct {
	Busy     bool `json:"busy"`
	Programs []struct {
		ID       string   `json:"id"`
		Name     string   `json:"name"`
		Dir      string   `json:"dir"`
		Terminal string   `json:"terminal"`
		Rex      string   `json:"rex"`
		Agent    bool     `json:"agent"`
		Beside   bool     `json:"beside_agent"`
		Kept     bool     `json:"kept"`
		Keeps    bool     `json:"keeps_awake"`
		State    string   `json:"state"`
		Doing    string   `json:"doing"`
		Age      int64    `json:"age_secs"`
		RSS      int64    `json:"rss_kb"`
		Started  []string `json:"started"`
	} `json:"programs"`
	Leftovers []struct {
		ID     string `json:"id"`
		Name   string `json:"name"`
		Closed int64  `json:"closed_at"`
		Stops  int64  `json:"stops_at"`
	} `json:"leftovers"`
	Problems []string `json:"problems"`
}

func (d *Daemon) proc(name string) string {
	return filepath.Join(cmp.Or(d.o.Proc, "/proc"), name)
}

// memory is what devbox has and what is used of it, in bytes.
func (d *Daemon) memory() (total, used int64) {
	data, err := os.ReadFile(d.proc("meminfo"))
	if err != nil {
		return 0, 0
	}
	v := map[string]int64{}
	for line := range strings.Lines(string(data)) {
		f := strings.Fields(line)
		if len(f) > 1 {
			n, _ := strconv.ParseInt(f[1], 10, 64)
			v[strings.TrimSuffix(f[0], ":")] = n << 10
		}
	}
	return v["MemTotal"], v["MemTotal"] - v["MemAvailable"]
}

// processors is how busy they were since it was asked last, 0 to 1.
func (d *Daemon) processors() float64 {
	data, err := os.ReadFile(d.proc("stat"))
	if err != nil {
		return 0
	}
	line, _, _ := strings.Cut(string(data), "\n")
	var idle, all uint64
	for i, f := range strings.Fields(line)[1:] {
		n, _ := strconv.ParseUint(f, 10, 64)
		if i < 8 {
			all += n
		}
		if i == 3 || i == 4 {
			idle += n
		}
	}
	d.loads.mu.Lock()
	defer d.loads.mu.Unlock()
	was := d.loads.last
	if all > was[1] && was[1] > 0 {
		d.loads.cpu = 1 - float64(idle-was[0])/float64(all-was[1])
	}
	d.loads.last = [2]uint64{idle, all}
	return d.loads.cpu
}

// inTerminals is the memory of what runs in each of Rex's terminals, by the terminal's id.
func (d *Daemon) inTerminals() map[string]int64 {
	out := map[string]int64{}
	dirs, _ := os.ReadDir(cmp.Or(d.o.Proc, "/proc"))
	for _, e := range dirs {
		if e.Name()[0] < '0' || e.Name()[0] > '9' {
			continue
		}
		data, err := os.ReadFile(d.proc(filepath.Join(e.Name(), "cgroup")))
		if err != nil {
			continue
		}
		_, id, ok := strings.Cut(string(data), "/terminal-")
		if !ok {
			continue
		}
		id = strings.TrimSpace(id)
		if i := strings.IndexByte(id, '/'); i >= 0 {
			id = id[:i]
		}
		if statm, err := os.ReadFile(d.proc(filepath.Join(e.Name(), "statm"))); err == nil {
			if f := strings.Fields(string(statm)); len(f) > 2 {
				// What is its own: what it shares with others would be counted again and again.
				rss, _ := strconv.ParseInt(f[1], 10, 64)
				shared, _ := strconv.ParseInt(f[2], 10, 64)
				out[id] += max(0, rss-shared) * int64(os.Getpagesize())
			}
		}
	}
	return out
}

// askBusy asks devbox what keeps it awake, at most every few seconds.
func (d *Daemon) askBusy(ctx context.Context) busy {
	l := &d.loads
	l.mu.Lock()
	if d.o.Now().Sub(l.busyAt) < 4*time.Second && !l.busyAt.IsZero() {
		defer l.mu.Unlock()
		return l.busy
	}
	l.busyAt = d.o.Now()
	l.mu.Unlock()
	out, err := d.run(ctx, "", "devbox", "busy", "--json")
	var b busy
	if err == nil {
		err = json.Unmarshal([]byte(out), &b)
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if err == nil {
		l.busy = b
	}
	return l.busy
}

// agentNeeds is what one more agent takes, as measured of the three with a small repository.
const agentNeeds = 700 << 20

func (d *Daemon) loadOf(ctx context.Context) map[string]any {
	d.loads.mu.Lock()
	d.loads.wanted = d.o.Now()
	d.loads.mu.Unlock()
	total, used := d.memory()
	terminals := d.inTerminals()
	b := d.askBusy(ctx)
	parts := []map[string]any{}
	rest := used
	titles, agents := map[string]string{}, map[string]string{}
	for _, s := range d.open() {
		k := s.now()
		id := k.Terminal.UUID()
		if id == "" {
			continue
		}
		titles[id], agents[id] = k.Title, k.Agent
		if n := min(terminals[id], rest); n > 0 {
			parts = append(parts, map[string]any{"name": k.Title, "bytes": n, "kind": "session"})
			rest -= n
		}
		delete(terminals, id)
	}
	var left int64
	for _, n := range terminals {
		left += n
	}
	if left = min(left, rest); left > 0 {
		parts = append(parts, map[string]any{"name": "Left running", "bytes": left, "kind": "leftover"})
		rest -= left
	}
	parts = append(parts, map[string]any{"name": "devbox itself", "bytes": max(0, rest), "kind": "system"})
	out := map[string]any{
		"memory": map[string]any{"total": total, "parts": parts}, "cpus": runtime.NumCPU(), "cpu": d.processors(), "disk": d.disk(),
		"history": d.curve(used), "keeping": d.keeping(b, titles, agents), "sleepsAfter": (5 * time.Minute).Milliseconds(),
		"room": int(max(0, total-used-total/20) / agentNeeds),
	}
	if line := awakeLine(b, d.open()); line != "" {
		out["awake"] = line
	}
	return out
}

func (d *Daemon) disk() map[string]int64 {
	var st syscall.Statfs_t
	if syscall.Statfs(cmp.Or(d.o.Code, "/"), &st) != nil {
		return map[string]int64{"used": 0, "total": 1}
	}
	size := st.Bsize
	return map[string]int64{"used": int64(st.Blocks-st.Bfree) * size, "total": int64(st.Blocks) * size} //nolint:gosec // sizes of disks
}

// curve is the memory in use over the last ten minutes, every 10 seconds.
func (d *Daemon) curve(now int64) []int64 {
	d.loads.mu.Lock()
	defer d.loads.mu.Unlock()
	out := []int64{}
	from := d.o.Now().Add(-10 * time.Minute)
	for _, r := range d.loads.history {
		if r.at.After(from) {
			out = append(out, r.memory)
		}
	}
	return append(out, now)
}

// keeping is what a person may stop: every program that is no session's agent, and what closed
// terminals left behind.
func (d *Daemon) keeping(b busy, titles, agents map[string]string) []map[string]any {
	out := []map[string]any{}
	for _, l := range b.Leftovers {
		out = append(out, map[string]any{"id": l.ID, "name": l.Name, "why": "Its terminal closed " + ago(d.o.Now().Unix()-l.Closed), "leftover": true, "bytes": 0})
	}
	for _, p := range b.Programs {
		if !p.Keeps && !p.Kept && p.State == "waiting" {
			continue
		}
		name, why := p.Name, "Running for "+span(time.Duration(p.Age)*time.Second)
		if p.Dir != "" {
			name += " in " + homely(d.o.Home, p.Dir)
		}
		if t := titles[p.Terminal]; t != "" && p.Agent {
			name = t
		}
		if p.Agent && p.Doing != "" {
			why = "Running " + p.Doing
		}
		if slices.ContainsFunc(out, func(o map[string]any) bool { return o["id"] == p.ID }) {
			continue
		}
		out = append(out, map[string]any{"id": p.ID, "name": name, "why": why, "leftover": false, "agent": p.Agent || p.Beside, "kept": p.Kept, "bytes": p.RSS << 10})
	}
	_ = agents
	return out
}

func ago(secs int64) string { return span(time.Duration(max(1, secs))*time.Second) + " ago" }

// awakeLine is what keeps devbox awake, in one sentence.
func awakeLine(b busy, open []*session) string {
	working := map[string]int{}
	for _, s := range open {
		if k := s.now(); s.bot != nil && k.State == devapi.Working {
			working[k.Agent]++
		}
	}
	var who []string
	n := 0
	for _, a := range []string{devapi.Claude, devapi.Codex, devapi.OpenCode} {
		if working[a] > 0 {
			who = append(who, agentName(a))
			n += working[a]
		}
	}
	if n > 0 {
		is := " is working."
		if len(who) > 1 {
			is = " are working."
		} else if n > 1 {
			return fmt.Sprintf("%d %s sessions are working.", n, who[0])
		}
		return listed(who) + is
	}
	for _, p := range b.Programs {
		if p.Keeps {
			return p.Name + " is running."
		}
	}
	return ""
}

func listed(names []string) string {
	if len(names) < 2 {
		return strings.Join(names, "")
	}
	return strings.Join(names[:len(names)-1], ", ") + " and " + names[len(names)-1]
}

func agentName(kind string) string {
	return map[string]string{devapi.Claude: "Claude Code", devapi.Codex: "Codex", devapi.OpenCode: "opencode"}[kind]
}

func (d *Daemon) load(w http.ResponseWriter, r *http.Request) error {
	return ok(w, d.loadOf(r.Context()))
}

// measure keeps what the curves are made of: every 10 s, thinned to every 5 min after a day.
func (d *Daemon) measure(ctx context.Context) {
	if rows, err := d.db.QueryContext(ctx, `SELECT at, memory FROM readings WHERE at > ? ORDER BY at`, d.o.Now().Add(-10*time.Minute).UnixMilli()); err == nil {
		for rows.Next() {
			var at, memory int64
			if rows.Scan(&at, &memory) == nil {
				d.loads.history = append(d.loads.history, reading{time.UnixMilli(at), memory})
			}
		}
		_ = errorsOf(rows.Err(), rows.Close())
	}
	tick := time.NewTicker(10 * time.Second)
	defer tick.Stop()
	for n := 0; ; n++ {
		now := d.o.Now()
		_, used := d.memory()
		cpu := d.processors()
		disk := d.disk()["used"]
		d.loads.mu.Lock()
		d.loads.history = append(d.loads.history, reading{now, used})
		if over := len(d.loads.history) - 70; over > 0 {
			d.loads.history = slices.Delete(d.loads.history, 0, over)
		}
		d.loads.mu.Unlock()
		if _, err := d.db.ExecContext(ctx, `INSERT OR REPLACE INTO readings (at, every, memory, cpu, disk) VALUES (?, 10, ?, ?, ?)`, now.UnixMilli(), used, cpu, disk); err != nil && ctx.Err() == nil {
			d.log.Warn("a reading was not kept", "error", err)
		}
		if n%360 == 0 {
			_, _ = d.db.ExecContext(ctx, `DELETE FROM readings WHERE at < ? AND at / 300000 = (SELECT r.at / 300000 FROM readings r WHERE r.at < readings.at ORDER BY r.at DESC LIMIT 1)`, now.Add(-24*time.Hour).UnixMilli())
		}
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		}
	}
}

func (d *Daemon) stopKeeper(w http.ResponseWriter, r *http.Request) error {
	args := []string{"devbox", "awake", "stop", r.PathValue("id")}
	if r.PathValue("id") == "" {
		args = []string{"devbox", "awake", "stop", "--leftovers"}
	}
	if _, err := d.run(r.Context(), "", args...); err != nil {
		return refused("It did not stop: " + err.Error())
	}
	d.stale()
	return ok(w, nil)
}

func (d *Daemon) keepKeeper(w http.ResponseWriter, r *http.Request) error {
	if _, err := d.run(r.Context(), "", "devbox", "awake", "keep", r.PathValue("id")); err != nil {
		return refused("It was not kept: " + err.Error())
	}
	d.stale()
	return ok(w, nil)
}

func (d *Daemon) stale() {
	d.loads.mu.Lock()
	d.loads.busyAt = time.Time{}
	d.loads.mu.Unlock()
}

// beside are the programs a session's agent started that still run, by name.
func (d *Daemon) beside(k kept) []string {
	var out []string
	for _, p := range d.askBusy(d.ctx).Programs {
		if p.Rex == k.Terminal.UUID() || p.Terminal == k.Terminal.UUID() {
			out = append(out, p.Started...)
			if !p.Agent {
				out = append(out, p.Name)
			}
		}
	}
	if d.docker != nil {
		out = append(out, d.docker.names(d.ctx, k.ID)...)
	}
	return out
}

// endPrograms ends what a closed terminal left in its group of processes, gently first.
func (d *Daemon) endPrograms(ctx context.Context, k kept) {
	id := k.Terminal.UUID()
	for i := range 20 {
		var left []int
		dirs, _ := os.ReadDir(cmp.Or(d.o.Proc, "/proc"))
		for _, e := range dirs {
			pid, err := strconv.Atoi(e.Name())
			if err != nil {
				continue
			}
			if data, err := os.ReadFile(d.proc(filepath.Join(e.Name(), "cgroup"))); err == nil && strings.Contains(string(data), "/terminal-"+id) {
				left = append(left, pid)
			}
		}
		if len(left) == 0 {
			return
		}
		sig := syscall.SIGTERM
		if i >= 10 {
			sig = syscall.SIGKILL
		}
		if i == 0 || i >= 10 {
			for _, pid := range left {
				_ = syscall.Kill(pid, sig)
			}
		}
		if pause(ctx, 200*time.Millisecond) != nil {
			return
		}
	}
}
