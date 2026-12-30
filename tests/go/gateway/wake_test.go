package gateway_test

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

func kinds(changes []map[string]any) []string {
	var out []string
	for _, change := range changes {
		kind := change["action"].(string)
		if stateful, ok := change["stateful"]; ok {
			kind += " stateful=" + map[bool]string{true: "true", false: "false"}[stateful.(bool)]
		}
		out = append(out, kind)
	}
	return out
}

func skipped(timing *gateway.PhaseTiming) bool {
	return timing != nil && timing.Skipped != nil && *timing.Skipped
}

func finished(timing *gateway.PhaseTiming) bool {
	return timing != nil && timing.End != nil && !skipped(timing)
}

func history(t testing.TB, h *harness) []map[string]any {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(h.stateDir, "history.json"))
	if os.IsNotExist(err) {
		return nil
	}
	var records []map[string]any
	if err := json.Unmarshal(data, &records); err != nil {
		t.Fatal(err)
	}
	return records
}

func TestWakeRestoresAStatefulVM(t *testing.T) {
	h := start(t, stoppedVM(true))
	if status := h.status(); status.VM != gateway.VMStopped && status.VM != gateway.VMUnknown {
		t.Fatalf("before the wake: %s", status.VM)
	}

	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if !wake.Done || wake.Error != nil || wake.Kind != gateway.WakeRestore || wake.Reason != "test" || wake.Current != nil {
		t.Fatalf("wake: %+v", wake)
	}
	for name, timing := range map[string]*gateway.PhaseTiming{"start": wake.Phases.Start, "rex": wake.Phases.Rex, "code": wake.Phases.Code, "sync": wake.Phases.Sync} {
		if !finished(timing) || skipped(timing) {
			t.Errorf("phase %s did not finish: %+v", name, timing)
		}
	}
	// The VM's clock is set to the host's and the repositories synced, by `devbox wake`.
	if wake.Sync == nil || wake.Sync.State != "done" || wake.Sync.Reason == nil || *wake.Sync.Reason != "wake (restore)" {
		t.Errorf("sync: %+v", wake.Sync)
	}
	if !slices.ContainsFunc(h.vm.Commands(), func(c string) bool { return strings.HasPrefix(c, "devbox wake --json --now ") }) {
		t.Errorf("commands in the devbox: %v", h.vm.Commands())
	}
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"start stateful=true"}) {
		t.Errorf("Incus state changes: %v", got)
	}
	if h.incus.Discarded("devbox") != 0 {
		t.Error("the wake threw the saved memory away instead of restoring it")
	}
	if status, stateful := h.incus.Instance("devbox"); status != "Running" || stateful {
		t.Errorf("instance: %s stateful=%v", status, stateful)
	}
	log := strings.Join(wake.Log, "\n")
	for _, line := range []string{"Restoring the devbox from its saved memory", "The devbox is running", "Rex is up", "code-server is up", "Set the devbox's clock, which was 60.0s off", "Ready in "} {
		if !strings.Contains(log, line) {
			t.Errorf("wake log lacks %q:\n%s", line, log)
		}
	}

	records := history(t, h)
	if len(records) != 1 || records[0]["kind"] != "restore" {
		t.Fatalf("history.json: %v", records)
	}
	phases := records[0]["phases"].(map[string]any)
	for _, phase := range []string{"start", "memory", "rex", "devrexd", "code", "sync"} {
		if _, recorded := phases[phase]; !recorded {
			t.Errorf("history lacks the duration of %s: %v", phase, phases)
		}
	}
	if len(phases) != 6 {
		t.Errorf("history records more than the phases: %v", phases)
	}
	if status := h.status(); status.Typical.Restore.Samples != 1 || status.Typical.Cold.Samples != 0 {
		t.Errorf("typical after one restore: %+v", status.Typical)
	}

	// A second request while awake is a no-op.
	<-h.gw.RequestWake("again", api.By{Cause: "a test", Name: "a test"})
	if got := len(h.incus.StateChanges()); got != 1 {
		t.Errorf("%d state changes after a wake request while awake", got)
	}
}

func TestWakeBootsAStoppedVMCold(t *testing.T) {
	h := start(t, stoppedVM(false))
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if !wake.Done || wake.Kind != gateway.WakeCold {
		t.Fatalf("wake: %+v", wake)
	}
	if !strings.Contains(strings.Join(wake.Log, "\n"), "Booting the devbox") {
		t.Errorf("log: %v", wake.Log)
	}
	if records := history(t, h); len(records) != 1 || records[0]["kind"] != "cold" {
		t.Errorf("history.json: %v", records)
	}
}

func TestWakeAttachesToARunningVM(t *testing.T) {
	// The VM runs but the editor does not answer yet, so the gateway cannot take the devbox
	// for awake before the wake is asked for, however quick its first look at the VM is.
	h := start(t, withCodeDown(), withTimings(func(t *gateway.Timings) { t.Poll = time.Hour }))
	asked := h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.vm.codeUp.Store(true)
	<-asked
	wake := h.wakeDone()
	if !wake.Done || wake.Kind != gateway.WakeAttach || !skipped(wake.Phases.Start) || !finished(wake.Phases.Code) {
		t.Fatalf("wake: %+v", wake)
	}
	if got := h.incus.StateChanges(); len(got) != 0 {
		t.Errorf("attaching must not change the devbox's state: %v", got)
	}
	if records := history(t, h); len(records) != 0 {
		t.Errorf("an attach is not a measurement: %v", records)
	}
	if !strings.Contains(strings.Join(wake.Log, "\n"), "The devbox is already running") {
		t.Errorf("log: %v", wake.Log)
	}
}

func TestWakeFallsBackToAColdBootWhenTheRestoreFails(t *testing.T) {
	h := start(t, stoppedVM(true))
	h.incus.Fail(incusfake.FailRestore, "Failed to restore instance state")
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if !wake.Done || wake.Error != nil || wake.Kind != gateway.WakeCold {
		t.Fatalf("wake: %+v", wake)
	}
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"start stateful=true", "start stateful=false"}) {
		t.Errorf("Incus state changes: %v", got)
	}
	if !strings.Contains(strings.Join(wake.Log, "\n"), "Restore failed (incus: Failed to restore instance state); booting fresh instead") {
		t.Errorf("log: %v", wake.Log)
	}
	if records := history(t, h); len(records) != 0 {
		t.Errorf("a fallback is not a measurement: %v", records)
	}
	if health := h.health(); health.Status != gateway.HealthOK {
		t.Errorf("health after a successful fallback: %+v", health)
	}
}

func TestWakeFailureIsReportedAndHealthShowsItForHalfAnHour(t *testing.T) {
	h := start(t, stoppedVM(false), withFakeClock())
	h.incus.Fail(incusfake.FailStart, "Failed to start device \"eth0\"")
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	const want = `incus: Failed to start device "eth0"`
	if wake.Done || wake.Error == nil || *wake.Error != want || wake.Current != nil {
		t.Fatalf("wake: %+v", wake)
	}
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"start stateful=false"}) {
		t.Errorf("a cold boot that fails is not retried: %v", got)
	}
	problem := "last wake failed: " + want
	if health := h.health(); health.Status != gateway.HealthProblem || !reflect.DeepEqual(health.Problems, []string{problem}) {
		t.Errorf("health: %+v", health)
	}
	if resp := h.get(codeHost, "/__devbox/health"); resp.code != 503 {
		t.Errorf("health: HTTP %d", resp.code)
	}
	h.clock.Advance(29 * time.Minute)
	eventually(t, "the next poll", func() bool { return reflect.DeepEqual(h.health().Problems, []string{problem}) })
	never(t, "health recovering before 30 minutes", func() bool { return h.health().Status == gateway.HealthOK })
	h.clock.Advance(2 * time.Minute)
	eventually(t, "health to recover 30 minutes after the failed wake", func() bool { return h.health().Status == gateway.HealthOK })

	// The next wake works and replaces the failed one.
	h.incus.Fail(incusfake.FailStart, "")
	<-h.gw.RequestWake("retry", api.By{Cause: "a test", Name: "a test"})
	if wake := h.wakeDone(); !wake.Done || wake.Reason != "retry" {
		t.Errorf("retry: %+v", wake)
	}
}

func TestWakeFailsWhenIncusIsDown(t *testing.T) {
	h := start(t, stoppedVM(true))
	eventually(t, "the first poll", func() bool { return h.status().VM == gateway.VMStopped })
	h.incus.Pause()
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if wake.Error == nil || !strings.HasPrefix(*wake.Error, "can't reach Incus: incus: ") || strings.Contains(*wake.Error, h.incus.Socket()) {
		t.Fatalf("wake: %+v", wake.Error)
	}
}

func TestWakeFailsWhenCodeServerDoesNotComeUp(t *testing.T) {
	h := start(t, stoppedVM(false))
	h.vm.codeUp.Store(false)
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if wake.Error == nil || *wake.Error != "code-server did not come up within 400ms" {
		t.Fatalf("wake error: %v", wake.Error)
	}
	if !finished(wake.Phases.Start) || wake.Phases.Sync != nil {
		t.Errorf("phases: %+v", wake.Phases)
	}
}

func TestETAUsesDefaultsWithoutHistory(t *testing.T) {
	h := start(t, stoppedVM(true))
	typical := h.status().Typical
	if typical.Restore != (gateway.WakeEstimate{Phases: gateway.PhaseDurations{Start: 10000, Rex: 500, Code: 1000, Sync: 8000}}) {
		t.Errorf("restore: %+v", typical.Restore)
	}
	if typical.Cold != (gateway.WakeEstimate{Phases: gateway.PhaseDurations{Start: 11500, Rex: 2000, Code: 4000, Sync: 10000}}) {
		t.Errorf("cold: %+v", typical.Cold)
	}
}

func TestETAIsTheMedianOfTheLastTenWakesOfTheSameKind(t *testing.T) {
	var records []string
	add := func(kind string, start int, rest string) {
		records = append(records, `{"kind": "`+kind+`", "at": 1, "total": 1, "phases": {"start": `+itoa(start)+rest+`}}`)
	}
	add("restore", 99999, `, "code": 99999`) // the 11th most recent restore: not sampled
	for i := 1; i <= 10; i++ {
		add("restore", i*100, `, "code": 700, "sync": `+itoa(i*10))
		add("cold", 5000, "") // other kinds do not count
	}
	h := start(t, stoppedVM(true), withHistory("["+strings.Join(records, ",")+"]"))
	typical := h.status().Typical
	// start: median of 100..1000 = 550. sync: median of 10..100 = 55. rex and ssh never recorded,
	// and cold's code and sync neither, so the defaults.
	if typical.Restore != (gateway.WakeEstimate{Phases: gateway.PhaseDurations{Start: 550, Rex: 500, Code: 700, Sync: 55}, Samples: 10}) {
		t.Errorf("restore: %+v", typical.Restore)
	}
	if typical.Cold != (gateway.WakeEstimate{Phases: gateway.PhaseDurations{Start: 5000, Rex: 2000, Code: 4000, Sync: 10000}, Samples: 10}) {
		t.Errorf("cold: %+v", typical.Cold)
	}
	done := h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	eventually(t, "the wake's own estimate", func() bool {
		w := h.status().Wake
		return w != nil && w.Kind == gateway.WakeRestore && w.ETA == typical.Restore
	})
	<-done
	if got := len(history(t, h)); got != 22 {
		t.Errorf("history has %d records after one more wake, want 22", got)
	}
}

func TestHistoryKeepsTheLastHundredWakes(t *testing.T) {
	record := `{"kind": "cold", "at": 1, "total": 1, "phases": {"start": 1}}`
	h := start(t, stoppedVM(false), withHistory("["+strings.Repeat(record+",", 99)+record+"]"))
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.wakeDone()
	records := history(t, h)
	if len(records) != 100 || records[99]["at"] == float64(1) || records[0]["at"] != float64(1) {
		t.Errorf("%d records; the newest is %v", len(records), records[len(records)-1])
	}
}

func TestAHundredPageLoadsStartTheVMOnce(t *testing.T) {
	h := start(t, stoppedVM(true))
	h.incus.SetDelays(150*time.Millisecond, 0)
	h.press("wake")
	var loads sync.WaitGroup
	for range 100 {
		loads.Add(1)
		go func() {
			defer loads.Done()
			if resp := h.get(codeHost, "/", page, h.in); !resp.boots() {
				t.Errorf("page load during the wake: HTTP %d %s", resp.code, resp.body)
			}
		}()
	}
	loads.Wait()
	if wake := h.wakeDone(); !wake.Done {
		t.Fatalf("wake: %+v", wake)
	}
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"start stateful=true"}) {
		t.Errorf("100 page loads caused these state changes: %v", got)
	}
	if resp := h.get(codeHost, "/", page, h.in); resp.body != "<html>code-server</html>" {
		t.Errorf("after the wake: %d %s", resp.code, resp.body)
	}
}

func TestAWakeDuringAStopWaitsThenStarts(t *testing.T) {
	h := start(t)
	h.awake()
	h.incus.SetDelays(0, 200*time.Millisecond)
	stopped := h.gw.Sleep("test", false)
	eventually(t, "the stop to begin", func() bool { return h.status().Phase == gateway.PhaseStopping })
	woken := h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	select {
	case <-woken:
		t.Fatal("the wake finished while the devbox was still stopping")
	case <-stopped:
	}
	<-woken
	if wake := h.wakeDone(); !wake.Done || wake.Kind != gateway.WakeRestore {
		t.Fatalf("wake after the stop: %+v", wake)
	}
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop stateful=true", "start stateful=true"}) {
		t.Errorf("state changes: %v", got)
	}
	// A stop requested while a wake runs does nothing: the wake wins.
	h.incus.SetDelays(200*time.Millisecond, 0)
	<-h.gw.Sleep("test", false)
	woken = h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	eventually(t, "the wake to begin", func() bool { return h.status().Phase == gateway.PhaseWaking })
	<-h.gw.Sleep("must be ignored", false)
	<-woken
	if status, _ := h.incus.Instance("devbox"); status != "Running" {
		t.Errorf("the devbox is %s after a sleep request during a wake", status)
	}
}

// ARCHITECTURE.md § Automatic updates: `devbox update` does not wake a sleeping VM, so the VM gets the devbox of the
// new release at its next wake, before `devbox wake` runs, over the gateway's own SSH.
func TestAVMThatSleptThroughAnUpdateGetsTheReleaseAtItsNextWake(t *testing.T) {
	release := filepath.Join(t.TempDir(), "releases", "v1.1.0", "devbox")
	if err := os.MkdirAll(filepath.Dir(release), 0o755); err != nil {
		t.Fatal(err)
	}
	binary := strings.Repeat("FAKE devbox v1.1.0\n", 50000) // about a megabyte
	if err := os.WriteFile(release, []byte(binary), 0o755); err != nil {
		t.Fatal(err)
	}
	h := start(t, stoppedVM(true), withVMDevbox(release))
	home := h.vm.sshd.Dir
	var found atomic.Bool
	synced := readContract(t, "wake.synced.jsonl")
	h.devbox("wake", func() (string, uint32) {
		_, err := os.Stat(filepath.Join(home, ".local/lib/devbox/current/devbox"))
		found.Store(err == nil)
		return synced, 0
	})
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	if wake := h.wakeDone(); !wake.Done || !slices.Contains(wake.Log, "Bringing devbox v1.1.0 into the devbox") {
		t.Fatalf("wake: %+v", wake)
	}
	installed := filepath.Join(home, ".local/lib/devbox/releases/v1.1.0/devbox")
	data, err := os.ReadFile(installed)
	info, _ := os.Stat(installed)
	if err != nil || string(data) != binary || info.Mode().Perm() != 0o755 {
		t.Fatalf("in the devbox: %v, %d bytes", err, len(data))
	}
	if target, _ := os.Readlink(filepath.Join(home, ".local/lib/devbox/current")); target != "releases/v1.1.0" {
		t.Errorf("current is %q", target)
	}
	// Before `devbox wake`, so the wake runs the new one: the stand-in for it finds it there.
	if !slices.ContainsFunc(h.vm.Commands(), func(c string) bool { return strings.HasPrefix(c, "devbox wake --json") }) {
		t.Errorf("commands in the devbox: %v", h.vm.Commands())
	}
	if !found.Load() {
		t.Error("devbox wake ran before the release was in the devbox")
	}
	if !strings.Contains(h.logs.String(), `msg="wake: brought devbox into the devbox" release=v1.1.0`) {
		t.Errorf("log:\n%s", h.logs.String())
	}
}

func TestAVMThatHasTheReleaseIsNotSentItAgain(t *testing.T) {
	release := filepath.Join(t.TempDir(), "releases", "v1.1.0", "devbox")
	if err := os.MkdirAll(filepath.Dir(release), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(release, []byte("FAKE devbox v1.1.0\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	h := start(t, stoppedVM(true), withVMDevbox(release))
	home := h.vm.sshd.Dir
	dir := filepath.Join(home, ".local/lib/devbox/releases/v1.1.0")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	// The release's own file, as `up` or an earlier wake put it there.
	if err := os.WriteFile(filepath.Join(dir, "devbox"), []byte("FAKE devbox v1.1.0\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	if wake := h.wakeDone(); !wake.Done || slices.Contains(wake.Log, "Bringing devbox v1.1.0 into the devbox") {
		t.Fatalf("wake: %+v", wake)
	}
	for _, session := range h.vm.sshd.Sessions() {
		if strings.Contains(session.Command, "cat >") {
			t.Errorf("sent again: %s", session.Command)
		}
	}
	if target, _ := os.Readlink(filepath.Join(home, ".local/lib/devbox/current")); target != "releases/v1.1.0" {
		t.Errorf("current is %q", target)
	}
}

// Another release's devbox under this release's name is not taken for the release because a
// file is there: the gateway asks for the file's checksum, and a file that is not the host
// release's is replaced, and said.
func TestAFileUnderTheReleasesNameThatIsNotTheReleaseIsReplacedAtTheWake(t *testing.T) {
	release := filepath.Join(t.TempDir(), "releases", "v1.3.0", "devbox")
	if err := os.MkdirAll(filepath.Dir(release), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(release, []byte("FAKE devbox v1.3.0\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	h := start(t, stoppedVM(true), withVMDevbox(release))
	home := h.vm.sshd.Dir
	dir := filepath.Join(home, ".local/lib/devbox/releases/v1.3.0")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "devbox"), []byte("FAKE devbox v1.2.0\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	if wake := h.wakeDone(); !wake.Done || !slices.Contains(wake.Log, "Replacing devbox v1.3.0 in the devbox: the file there was not that release's") {
		t.Fatalf("wake: %+v", wake)
	}
	if data, _ := os.ReadFile(filepath.Join(dir, "devbox")); string(data) != "FAKE devbox v1.3.0\n" {
		t.Errorf("in the devbox: %q", data)
	}
	if target, _ := os.Readlink(filepath.Join(home, ".local/lib/devbox/current")); target != "releases/v1.3.0" {
		t.Errorf("current is %q", target)
	}
	// Said with what was there and what is there now.
	was, now := sha256.Sum256([]byte("FAKE devbox v1.2.0\n")), sha256.Sum256([]byte("FAKE devbox v1.3.0\n"))
	want := `msg="wake: devbox in the devbox was not its release's file, and was replaced" release=v1.3.0 was=` + hex.EncodeToString(was[:]) + " now=" + hex.EncodeToString(now[:])
	if !strings.Contains(h.logs.String(), want) {
		t.Errorf("log:\n%s", h.logs.String())
	}
}

// A VM woken from its saved memory goes on from the time it went to sleep at.
// The wake sets its clock to the host's first, before Rex, code-server and the sync, and with
// the host's time at that moment, however long it slept.
func TestAWakeFromSavedMemorySetsTheClockFirst(t *testing.T) {
	h := start(t, stoppedVM(true))
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if wake.Error != nil {
		t.Fatalf("wake: %+v", wake)
	}
	commands := h.vm.Commands()
	clock := slices.IndexFunc(commands, func(c string) bool {
		return strings.HasPrefix(c, "sudo -n /usr/local/sbin/devbox-set-clock ")
	})
	if clock < 0 {
		t.Fatalf("the clock was not set: %v", commands)
	}
	seconds, err := strconv.ParseInt(strings.TrimPrefix(commands[clock], "sudo -n /usr/local/sbin/devbox-set-clock "), 10, 64)
	if err != nil {
		t.Fatalf("set to %q", commands[clock])
	}
	if drift := time.Since(time.Unix(seconds, 0)); drift < 0 || drift > time.Minute {
		t.Errorf("set to %d, not the server's time", seconds)
	}
	for _, later := range []string{"rex ", "devbox wake "} {
		at := slices.IndexFunc(commands, func(c string) bool { return strings.HasPrefix(c, later) })
		if at >= 0 && at < clock {
			t.Errorf("%q ran before the clock was set: %v", later, commands)
		}
	}
	if log := strings.Join(wake.Log, "\n"); !strings.Contains(log, "Set the devbox's clock to the server's") {
		t.Errorf("wake log:\n%s", log)
	}
	for _, problem := range h.health().Problems {
		if strings.HasPrefix(problem, "VM clock") {
			t.Errorf("health: %q", problem)
		}
	}
}

// A clock that cannot be set is said in the wake's log and in the health, never passed over.
func TestAClockThatCannotBeSetIsSaid(t *testing.T) {
	h := start(t, stoppedVM(true), withTimings(func(timings *gateway.Timings) { timings.RexTimeout = 200 * time.Millisecond }))
	h.vm.sshd.Program("sudo", func(_ []string, _ io.Reader, _, stderr io.Writer) uint32 {
		_, _ = io.WriteString(stderr, "sudo: a password is required\n")
		return 1
	})
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	wake := h.wakeDone()
	if log := strings.Join(wake.Log, "\n"); !strings.Contains(log, "The devbox's clock could not be set: ") {
		t.Errorf("wake log:\n%s", log)
	}
	if !slices.ContainsFunc(h.health().Problems, func(p string) bool { return strings.HasPrefix(p, "VM clock not set after its wake: ") }) {
		t.Errorf("health: %v", h.health().Problems)
	}
}

// A VM that was running is not woken, and its clock is its own: nothing is set.
func TestAnAttachSetsNoClock(t *testing.T) {
	h := start(t)
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"}) // over at once when the gateway has seen that all of it is up
	if slices.ContainsFunc(h.vm.Commands(), func(c string) bool { return strings.HasPrefix(c, "sudo ") }) {
		t.Errorf("commands: %v", h.vm.Commands())
	}
}
