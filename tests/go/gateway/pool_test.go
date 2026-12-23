package gateway_test

import (
	"net/http"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/gateway"
)

const gib = uint64(1) << 30

// pool waits for the gateway's measure of the storage pool to satisfy condition and returns it.
func (h *harness) pool(what string, condition func(gateway.Pool) bool) gateway.Pool {
	h.t.Helper()
	var found gateway.Pool
	eventually(h.t, "the pool: "+what, func() bool {
		pool := h.status().Pool
		if pool == nil || !condition(*pool) {
			return false
		}
		found = *pool
		return true
	})
	return found
}

func (h *harness) problems(what string, want ...string) {
	h.t.Helper()
	if want == nil {
		want = []string{}
	}
	var got []string
	deadline := time.Now().Add(8 * time.Second)
	for {
		if got = h.health().Problems; reflect.DeepEqual(got, want) {
			return
		}
		if time.Now().After(deadline) {
			h.t.Fatalf("%s: health problems %q, want %q", what, got, want)
		}
		time.Sleep(3 * time.Millisecond)
	}
}

// The fake VM has 8 GiB of memory, and a day of building on a 100 GiB pool is 10 GiB.

func TestAPoolWithPlentyOfRoomIsShownAndHealthy(t *testing.T) {
	h := start(t)
	h.awake()
	if pool := h.status().Pool; pool != nil {
		t.Errorf("an instance whose pool Incus does not name has no pool in the status: %+v", pool)
	}
	h.incus.SetPool("default", "zfs", "", 100*gib, 40*gib)
	pool := h.pool("measured", func(gateway.Pool) bool { return true })
	want := gateway.Pool{
		CheckedAt: pool.CheckedAt, Driver: "zfs", FreeBytes: int(60 * gib), Known: "yes", Name: "default",
		SleepBytes: int(8 * gib), SleepFits: true, TotalBytes: int(100 * gib), UsedBytes: int(40 * gib),
	}
	if pool != want || pool.CheckedAt == 0 {
		t.Errorf("pool: %+v", pool)
	}
	matchesContract[gateway.Status](t, h.get(codeHost, "/__devbox/status").body)
	h.problems("plenty of room")
}

func TestANearlyFullPoolIsAHealthProblemThatEndsAtAHigherLimit(t *testing.T) {
	const problem = "storage pool is nearly full: default has 15.0 GiB free of 100.0 GiB"
	h := start(t)
	h.awake()
	// Awake, the next sleep needs 8 GiB: the alarm starts under 18 GiB and ends at 23 GiB.
	h.incus.SetPool("default", "zfs", "", 100*gib, 82*gib)
	h.pool("at the limit", func(p gateway.Pool) bool { return p.FreeBytes == int(18*gib) })
	h.problems("exactly at the limit")
	h.incus.SetPool("default", "zfs", "", 100*gib, 85*gib)
	h.problems("under the limit", problem)
	if resp := h.get(codeHost, "/__devbox/health"); resp.code != http.StatusServiceUnavailable {
		t.Errorf("health with a nearly full pool: HTTP %d", resp.code)
	}
	if pool := h.status().Pool; !pool.Low || !pool.SleepFits {
		t.Errorf("pool: %+v", pool)
	}
	h.incus.SetPool("default", "zfs", "", 100*gib, 80*gib)
	h.pool("between the limits", func(p gateway.Pool) bool { return p.FreeBytes == int(20*gib) })
	h.problems("between the limits, once it was low", "storage pool is nearly full: default has 20.0 GiB free of 100.0 GiB")
	h.incus.SetPool("default", "zfs", "", 100*gib, 77*gib)
	h.problems("at the limit that ends it")
	h.incus.SetPool("default", "zfs", "", 100*gib, 80*gib)
	h.pool("between the limits again", func(p gateway.Pool) bool { return p.FreeBytes == int(20*gib) })
	never(t, "the alarm coming back between the limits", func() bool { return len(h.health().Problems) > 0 })
}

func TestAFullPoolIsAProblemWhileTheVMSleepsAndNeverWakesIt(t *testing.T) {
	h := start(t, stoppedVM(true))
	h.incus.SetPool("default", "btrfs", "", 100*gib, 95*gib)
	// The memory is saved already, so only the day of building is missing; btrfs's own count is
	// not readable on this host, so Incus's number is the most there can be.
	h.problems("asleep", "storage pool is nearly full: default has at most 5.0 GiB free of 100.0 GiB")
	pool := h.status().Pool
	if pool.Known != "at-most" || pool.SleepBytes != 0 || !pool.SleepFits || !pool.Low {
		t.Errorf("pool: %+v", pool)
	}
	if health := h.health(); health.VM != gateway.VMStopped {
		t.Errorf("the devbox: %s", health.VM)
	}
	if changes := h.incus.StateChanges(); len(changes) != 0 || len(h.vm.Commands()) != 0 {
		t.Errorf("the devbox was touched: %v %v", changes, h.vm.Commands())
	}
}

func TestASleepThatWouldNotFitIsNotTried(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	h.incus.SetPool("default", "zfs", "", 100*gib, 93*gib)
	const problem = "storage pool is nearly full: default has 7.0 GiB free of 100.0 GiB, and saving the VM's memory needs 8.0 GiB, so it stays awake"
	h.problems("no room for the memory", problem)
	h.clock.Advance(16 * time.Minute)
	h.pool("looked at again at the new time", func(p gateway.Pool) bool { return p.CheckedAt == int(h.clock.Now().UnixMilli()) })
	never(t, "a sleep whose memory would not fit", func() bool { return h.asleep() || len(h.incus.StateChanges()) > 0 })
	if pool := h.status().Pool; pool.SleepFits || !pool.Low {
		t.Errorf("pool: %+v", pool)
	}
	resp := h.do("POST", codeHost, "/__devbox/sleep", "{}", jsonBody, cookie(h.login()))
	if resp.code != http.StatusConflict || !strings.Contains(resp.body, "so it stays awake") {
		t.Errorf("a sleep asked for: HTTP %d %s", resp.code, resp.body)
	}
	if h.asleep() {
		t.Error("the devbox was stopped")
	}

	// Exactly the memory fits.
	h.incus.SetPool("default", "zfs", "", 100*gib, 92*gib)
	eventually(t, "the devbox to sleep once its memory fits", h.asleep)
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop stateful=true"}) {
		t.Errorf("state changes: %v", got)
	}
}

// The pool is looked at again just before the stop: what filled it since the last look calls
// the sleep off, rather than have Incus fail to save the memory and shut the VM down instead.
func TestThePoolIsMeasuredJustBeforeTheStop(t *testing.T) {
	h := start(t, withTimings(func(timings *gateway.Timings) { timings.PoolPoll = time.Hour }))
	h.awake()
	h.incus.SetPool("default", "zfs", "", 100*gib, 40*gib)
	h.pool("plenty", func(p gateway.Pool) bool { return p.FreeBytes == int(60*gib) })
	h.incus.SetPool("default", "zfs", "", 100*gib, 99*gib)
	<-h.gw.Sleep("test", false)
	if status := h.status(); status.VM != gateway.VMRunning || status.Phase != gateway.PhaseIdle || status.LastStop != nil || status.Pool.SleepFits {
		t.Errorf("after the sleep that was called off: %+v, pool %+v", status, status.Pool)
	}
	if changes := h.incus.StateChanges(); len(changes) != 0 {
		t.Errorf("state changes: %v", changes)
	}
	if !strings.Contains(h.logs.String(), "sleep: called off") {
		t.Error("the log does not say why")
	}
}

func TestAShutdownNeedsNoRoom(t *testing.T) {
	h := start(t, withFakeClock(), withConfig("[sleep]\nidle = \"15m\"\nmin_up = \"5m\"\nmode = \"shutdown\""))
	h.awake()
	h.incus.SetPool("default", "zfs", "", 100*gib, 95*gib)
	h.problems("only the day of building is missing", "storage pool is nearly full: default has 5.0 GiB free of 100.0 GiB")
	h.clock.Advance(16 * time.Minute)
	eventually(t, "the devbox to be shut down", h.asleep)
}

func TestAPoolIncusCannotMeasureIsUnknownAndNotAProblem(t *testing.T) {
	h := start(t, withFakeClock())
	h.awake()
	h.incus.SetPool("default", "lvm", "", 100*gib, 99*gib)
	h.incus.SilencePool("default")
	pool := h.pool("asked", func(gateway.Pool) bool { return true })
	if pool.Known != "no" || pool.Low || !pool.SleepFits || pool.FreeBytes != 0 || pool.TotalBytes != 0 ||
		pool.Error != "incus: Failed to get the storage pool's resources: not supported" {
		t.Errorf("pool: %+v", pool)
	}
	h.problems("unknown")
	// What is not known keeps nothing awake.
	h.clock.Advance(16 * time.Minute)
	eventually(t, "the devbox to sleep", h.asleep)
}

// btrfs as it was measured (ARCHITECTURE.md § Outside programs): no metadata left and nothing
// unallocated, while the free blocks Incus counts are 45% of the pool.
func TestBtrfsIsMeasuredByItsOwnCount(t *testing.T) {
	h := start(t, stoppedVM(true))
	const root = "/sys/fs/btrfs/d8a6a173-5fa8-4127-b876-d8db43a93c92/"
	h.disks.SetFile("/proc/self/mountinfo", "22 1 8:2 / / rw,relatime - ext4 /dev/sda2 rw\n"+
		"99 22 0:55 / /var/lib/incus/storage-pools/default rw,relatime - btrfs /dev/loop0 rw,ssd,discard=async,space_cache=v2,subvolid=5,subvol=/\n")
	h.disks.SetFile("/sys/fs/btrfs/features/free_space_tree", "0\n")
	h.disks.SetFile("/sys/fs/btrfs/11111111-2222-3333-4444-555555555555/devices/sdb1/size", "1\n")
	for file, value := range map[string]string{
		"label": "default", "devices/loop0/size": "4194304", "allocation/global_rsv_size": "5767168",
		"allocation/data/total_bytes": "1906573312", "allocation/data/bytes_used": "956301312", "allocation/data/disk_total": "1906573312",
		"allocation/metadata/total_bytes": "111542272", "allocation/metadata/bytes_used": "101793792", "allocation/metadata/disk_total": "223084544",
		"allocation/system/total_bytes": "8388608", "allocation/system/bytes_used": "16384", "allocation/system/disk_total": "16777216",
	} {
		h.disks.SetFile(root+file, value+"\n")
	}
	h.incus.SetPool("default", "btrfs", "", 2147483648, 1165688832)
	h.problems("out of metadata", "storage pool is nearly full: default has 0.0 GiB free of 2.0 GiB (btrfs has no room left for metadata)")
	if pool := h.status().Pool; pool.Known != "yes" || pool.Cap != "metadata" || pool.FreeBytes != 0 || pool.UsedBytes != 1165688832 {
		t.Errorf("pool: %+v", pool)
	}
}

func TestAPoolInAFileIsNoRoomierThanTheDiskUnderIt(t *testing.T) {
	h := start(t, stoppedVM(true))
	// The gateway's user is not let into Incus's disks directory: it asks the one above.
	h.disks.SetFree("/var/lib/incus", 5*gib)
	h.incus.SetPool("default", "zfs", "/var/lib/incus/disks/default.img", 100*gib, 40*gib)
	h.problems("the disk under the file", "storage pool is nearly full: default has 5.0 GiB free of 100.0 GiB (the disk under the pool's file has no more)")
	if pool := h.status().Pool; pool.Cap != "file" || pool.FreeBytes != int(5*gib) {
		t.Errorf("pool: %+v", pool)
	}
	// A file that is written out in full takes no more from the disk under it.
	h.disks.SetSize("/var/lib/incus/disks/default.img", 100*gib, 100*gib)
	h.disks.SetFree("/var/lib/incus/disks", 5*gib)
	h.problems("a file that cannot grow")
}

func TestANearlyFullPoolAsksTheRunningVMToPruneItsCachesOnce(t *testing.T) {
	h := start(t)
	h.awake()
	h.incus.SetPool("default", "zfs", "", 100*gib, 85*gib)
	h.pool("nearly full", func(p gateway.Pool) bool { return p.Low })
	tightened := func() int {
		n := 0
		for _, command := range h.vm.Commands() {
			if strings.Contains(command, "devbox clean --auto --tight") {
				n++
			}
		}
		return n
	}
	eventually(t, "the devbox asked to prune", func() bool { return tightened() == 1 })
	h.incus.SetPool("default", "zfs", "", 100*gib, 86*gib)
	h.pool("measured again", func(p gateway.Pool) bool { return p.FreeBytes == int(14*gib) })
	never(t, "a second ask within six hours", func() bool { return tightened() > 1 })
}
