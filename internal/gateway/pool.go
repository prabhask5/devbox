package gateway

import (
	"context"
	"fmt"
	"path"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/config"
	"github.com/prabhask5/devbox/internal/incus"
	"github.com/prabhask5/devbox/internal/pool"
	"github.com/prabhask5/devbox/internal/sys"
)

// poolWatch is what the gateway knows of the storage pool under the VM. Incus is asked, and
// the host's /proc and /sys read; the VM is never woken or asked for it.
type poolWatch struct {
	name   string    // the pool of the VM's root disk, from the last poll; "" when Incus names none
	memory uint64    // the VM's memory limit, which a sleep saves at most
	saved  bool      // the VM is stopped with its memory saved: the next sleep's room is taken already
	at     time.Time // when it was last measured; zero before the first time
	driver string
	space  pool.Space
	need   uint64 // what the next sleep writes
	low    bool   // nearly full, a health problem
	// tightAt is when the VM was last asked to prune to half its limits.
	tightAt time.Time
	err     string // why it could not be measured
}

// blocked reports whether a sleep would not fit: the VM stays awake rather than lose its
// memory to a stop that cannot save it.
func (p *poolWatch) blocked() bool { return !p.at.IsZero() && !p.space.Fits(p.need) }

func gib(bytes uint64) string {
	return strconv.FormatFloat(float64(bytes)/pool.GiB, 'f', 1, 64) + " GiB"
}

// problem is what health says of a pool that is nearly full. Its beginning is what monitors
// match on.
func (p *poolWatch) problem() string {
	free := gib(p.space.Free)
	if p.space.Known == pool.AtMost {
		free = "at most " + free
	}
	text := fmt.Sprintf("storage pool is nearly full: %s has %s free of %s", p.name, free, gib(p.space.Total))
	switch p.space.Cap {
	case pool.CapMetadata:
		text += " (btrfs has no room left for metadata)"
	case pool.CapFile:
		text += " (the disk under the pool's file has no more)"
	}
	if p.blocked() {
		text += ", and saving the VM's memory needs " + gib(p.need) + ", so it stays awake"
	}
	return text
}

// report is the pool in /__devbox/status; nil before anything was measured.
func (p *poolWatch) report() *Pool {
	if p.at.IsZero() {
		return nil
	}
	return &Pool{
		Cap: p.space.Cap, CheckedAt: int(p.at.UnixMilli()), Driver: p.driver, Error: p.err,
		FreeBytes: int(p.space.Free), Known: string(p.space.Known), Low: p.low, Name: p.name, //nolint:gosec // sizes of disks
		SleepBytes: int(p.need), SleepFits: !p.blocked(), TotalBytes: int(p.space.Total), UsedBytes: int(p.space.Used), //nolint:gosec // sizes of disks
	}
}

// watchPool measures the pool when that is due: every Timings.PoolPoll, and at once when the
// VM's pool, memory or saved state is not what was measured with.
func (g *Gateway) watchPool(ctx context.Context, client *incus.Client, s *settings, instance incus.Instance) {
	saved := instance.Status == "Stopped" && instance.Stateful
	g.mu.Lock()
	p := &g.pool
	changed := p.name != instance.Pool || p.memory != instance.Memory || p.saved != saved
	p.name, p.memory, p.saved = instance.Pool, instance.Memory, saved
	due := changed || p.at.IsZero() || g.now().Sub(p.at) >= g.t.PoolPoll
	g.mu.Unlock()
	if due {
		g.measurePool(ctx, client, s)
	}
}

// measurePool asks Incus how full the pool is and records it. It returns whether a sleep fits.
func (g *Gateway) measurePool(ctx context.Context, client *incus.Client, s *settings) bool {
	g.mu.Lock()
	// (a VM that was just woken has nothing saved any more, whatever the last look at it found)
	name, memory, saved := g.pool.name, g.pool.memory, g.pool.saved && g.vm != VMRunning
	g.mu.Unlock()
	if name == "" {
		g.update(func() { g.pool = poolWatch{} })
		return true
	}
	found, err := client.Pool(ctx, name)
	input := pool.Input{Driver: found.Driver, Total: found.Total, Used: found.Used}
	if err == nil {
		if found.Driver == "btrfs" {
			input.Btrfs = btrfsCount(g.disks, name)
		}
		input.File = fileUnder(g.disks, found.Source)
	}
	space := pool.Measure(input)
	need := uint64(0)
	if s.host.Sleep.Mode == config.SleepStateful && !saved {
		need = memory
	}
	fits := true
	tighten := false
	g.update(func() {
		p := &g.pool
		wasLow, wasBlocked := p.low, p.blocked()
		p.at, p.driver, p.space, p.need, p.err = g.now(), found.Driver, space, need, ""
		if err != nil {
			p.err = err.Error()
		}
		p.low = space.Low(need, wasLow)
		if saved && err == nil {
			g.settleSave()
		}
		fits = !p.blocked()
		switch {
		case p.low && !wasLow:
			g.log.Warn("pool: nearly full", "problem", p.problem())
		case !p.low && wasLow:
			g.log.Info("pool: there is room again", "pool", name, "free", gib(space.Free))
		case !fits && !wasBlocked:
			g.log.Warn("pool: a sleep does not fit", "problem", p.problem())
		}
		// A pool that is nearly full while the VM runs: it prunes its caches to half their
		// limits, at most every six hours. A sleeping VM is not woken for it.
		if p.low && g.vm == VMRunning && g.now().Sub(p.tightAt) >= 6*time.Hour {
			p.tightAt, tighten = g.now(), true
		}
	})
	if tighten {
		// The prune outlives this measure, whose context ends with it.
		go g.tighten(context.WithoutCancel(ctx))
	}
	return fits
}

// tighten runs `devbox clean --tight` in the VM, for a pool that is nearly full.
func (g *Gateway) tighten(parent context.Context) {
	ctx, cancel := context.WithTimeout(parent, 15*time.Minute)
	defer cancel()
	if err := g.runInVM(ctx, vmTighten, func([]byte) {}); err != nil {
		g.log.Warn("pool: the devbox could not prune its caches", "err", err)
		return
	}
	g.log.Info("pool: the devbox pruned its caches to half their limits")
}

// roomToSleep measures the pool just before a stop that saves the VM's memory. When the memory
// does not fit, it ends the sleep and returns false: a stateful stop that fails falls back to a
// shutdown, which would end everything that runs in the VM.
func (g *Gateway) roomToSleep(ctx context.Context, client *incus.Client, s *settings, done chan struct{}) bool {
	if s.host.Sleep.Mode != config.SleepStateful || g.measurePool(ctx, client, s) {
		return true
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	g.log.Warn("sleep: called off", "why", g.pool.problem())
	g.decide(DecisionRefused, "the sleep was called off before the save: "+g.pool.problem())
	g.answerAsk("refused", g.pool.problem())
	g.phase, g.stopDone, g.sleeping = PhaseIdle, nil, nil
	g.tellNothing()
	g.transitions++
	g.publishLocked()
	close(done)
	return false
}

// btrfsCount reads btrfs's own count of the pool's file system from /sys/fs/btrfs, which
// anyone may read: the file system mounted at Incus's place for the pool, else the one with
// the pool's name as its label (Incus labels what it makes). nil when it cannot be found or
// read.
func btrfsCount(disks sys.Disks, name string) *pool.Btrfs {
	const root = "/sys/fs/btrfs"
	device := ""
	mounts, _ := disks.ReadFile("/proc/self/mountinfo")
	for line := range strings.SplitSeq(string(mounts), "\n") {
		// "36 25 0:31 / /var/lib/incus/storage-pools/default rw - btrfs /dev/loop0 rw,…"
		before, after, found := strings.Cut(line, " - ")
		fields, source := strings.Fields(before), strings.Fields(after)
		if found && len(fields) >= 5 && len(source) >= 2 && source[0] == "btrfs" && strings.HasSuffix(fields[4], "/storage-pools/"+name) {
			device = path.Base(source[1])
		}
	}
	ids, _ := disks.ReadDir(root)
	uuid := ""
	for _, id := range ids {
		devices, _ := disks.ReadDir(path.Join(root, id, "devices"))
		label, _ := disks.ReadFile(path.Join(root, id, "label"))
		for _, d := range devices {
			if device != "" && d == device {
				uuid = id
			}
		}
		if uuid == "" && device == "" && strings.TrimSpace(string(label)) == name {
			uuid = id
		}
	}
	if uuid == "" {
		return nil
	}
	ok := true
	read := func(file string) uint64 {
		data, err := disks.ReadFile(path.Join(root, uuid, "allocation", file))
		value, parseErr := strconv.ParseUint(strings.TrimSpace(string(data)), 10, 64)
		if err != nil || parseErr != nil {
			ok = false
		}
		return value
	}
	count := &pool.Btrfs{
		DataTotal: read("data/total_bytes"), DataUsed: read("data/bytes_used"), DataDisk: read("data/disk_total"),
		MetaTotal: read("metadata/total_bytes"), MetaUsed: read("metadata/bytes_used"), MetaDisk: read("metadata/disk_total"),
		SystemDisk: read("system/disk_total"), Reserve: read("global_rsv_size"),
	}
	if !ok {
		return nil
	}
	return count
}

// fileUnder looks at the disk under a pool that is a file (Incus's default: a sparse file
// under its own directory, named by the pool's source). The gateway's user may not be let into
// the directory, so the room is asked of the nearest directory above that it may ask. nil for
// a pool that is not a file, and when nothing can be asked.
func fileUnder(disks sys.Disks, source string) *pool.File {
	if !strings.HasPrefix(source, "/") || strings.HasPrefix(source, "/dev/") {
		return nil
	}
	size, onDisk, err := disks.File(source)
	if err != nil && !strings.HasSuffix(source, ".img") {
		return nil // a directory, or something else that is not a pool's file
	}
	for dir := path.Dir(source); ; dir = path.Dir(dir) {
		if free, err := disks.Free(dir); err == nil {
			return &pool.File{HostFree: free, Size: size, OnDisk: onDisk}
		}
		if dir == "/" {
			return nil
		}
	}
}
