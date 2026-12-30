package gateway_test

import (
	"io"
	"path/filepath"
	"reflect"
	"slices"
	"strconv"
	"testing"

	"github.com/prabhask5/devbox/internal/api"
	"github.com/prabhask5/devbox/internal/gateway"
	incusfake "github.com/prabhask5/devbox/tests/fakes/incus"
)

// askSize writes what `devbox up` writes for a new size at the next sleep.
func (h *harness) askSize(asked int, memory string) {
	h.writeFile(filepath.Join(h.configDir, "resize.json"), `{"v": 1, "asked": `+strconv.Itoa(asked)+`, "said": "4 CPUs, `+memory+` of memory, 100GiB of disk",
 "size": {"cpu": "4", "memory": "`+memory+`", "root_name": "root", "root": {"type": "disk", "path": "/", "pool": "default", "size": "100GiB", "size.state": "200GiB"}}}`, 0o640)
}

// Memory that was saved cannot be restored into another size: the next sleep shuts the devbox
// down, gives it the size root asked for, and the wake after it boots. The sleep after that saves
// its memory as ever.
func TestTheNextSleepGivesTheDevboxItsNewSize(t *testing.T) {
	h := start(t)
	h.awake()
	h.askSize(1, "8GiB")
	<-h.gw.Sleep("test", false)
	if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop"}) {
		t.Errorf("state changes: %v", got)
	}
	if cpu, memory, disk := h.incus.Size("devbox"); cpu != "4" || memory != "8GiB" || disk != "100GiB" {
		t.Errorf("the size: %s %s %s", cpu, memory, disk)
	}
	if status := h.status(); status.VM != gateway.VMStopped || status.LastStop.Mode != "shutdown (new size)" {
		t.Errorf("after the sleep: %s %+v", status.VM, status.LastStop)
	}
	if !hasDecision(h.decisions(), gateway.DecisionResized, "the devbox has its new size: 4 CPUs, 8GiB of memory, 100GiB of disk") ||
		!hasDecision(h.decisions(), gateway.DecisionSlept, "asleep (shut down for its new size): test") {
		t.Errorf("decisions: %+v", h.decisions())
	}
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	if wake := h.wakeDone(); wake.Kind != gateway.WakeCold {
		t.Errorf("the wake after it: %s", wake.Kind)
	}
	<-h.gw.Sleep("test", false)
	if got := kinds(h.incus.StateChanges()); got[len(got)-1] != "stop stateful=true" {
		t.Errorf("the sleep after that: %v", got)
	}
	// Asked again, for another size, it is done again.
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.wakeDone()
	h.askSize(2, "6GiB")
	<-h.gw.Sleep("test", false)
	if _, memory, _ := h.incus.Size("devbox"); memory != "6GiB" {
		t.Errorf("the second size: %s", memory)
	}
}

// A size Incus refuses costs one shutdown, not one at every sleep; health says it until the next
// ask.
func TestASizeIncusRefusesIsSaidAndNotTriedAgain(t *testing.T) {
	h := start(t)
	h.awake()
	h.askSize(1, "8GiB")
	h.incus.Fail(incusfake.FailResize, "Failed to resize the root disk: not enough space")
	<-h.gw.Sleep("test", false)
	problem := "the devbox's new size was not set: incus: Failed to resize the root disk: not enough space"
	if health := h.health(); !reflect.DeepEqual(health.Problems, []string{problem}) {
		t.Errorf("health: %+v", health)
	}
	h.incus.Fail(incusfake.FailResize, "")
	<-h.gw.RequestWake("test", api.By{Cause: "a test", Name: "a test"})
	h.wakeDone()
	<-h.gw.Sleep("test", false)
	if got := kinds(h.incus.StateChanges()); got[len(got)-1] != "stop stateful=true" {
		t.Errorf("the next sleep: %v", got)
	}
	h.askSize(2, "7GiB")
	eventually(t, "the problem to go with the next ask", func() bool { return h.health().Status == gateway.HealthOK })
}

// Only a size is taken: a file that says anything else changes nothing, and the sleep is one as
// ever.
func TestOnlyASizeIsGivenToTheDevbox(t *testing.T) {
	for name, text := range map[string]string{
		"not json":          "{",
		"no root disk":      `{"v": 1, "asked": 1, "said": "x", "size": {"cpu": "4", "memory": "8GiB"}}`,
		"another disk":      `{"v": 1, "asked": 1, "said": "x", "size": {"cpu": "4", "memory": "8GiB", "root_name": "x", "root": {"type": "disk", "path": "/mnt", "source": "/"}}}`,
		"a version to come": `{"v": 2, "asked": 1, "said": "x", "size": {}}`,
	} {
		t.Run(name, func(t *testing.T) {
			h := start(t)
			h.awake()
			h.writeFile(filepath.Join(h.configDir, "resize.json"), text, 0o640)
			<-h.gw.Sleep("test", false)
			if got := kinds(h.incus.StateChanges()); !reflect.DeepEqual(got, []string{"stop stateful=true"}) {
				t.Errorf("state changes: %v", got)
			}
			for _, r := range h.incus.Requests() {
				if r.Method == "PATCH" {
					t.Errorf("sent to Incus: %+v", r)
				}
			}
		})
	}
}

// The shells are told what is about to happen: this sleep ends them and the agents, which one
// that saves the memory does not.
func TestShellsAreToldThatTheNewSizeEndsThem(t *testing.T) {
	h := start(t)
	var told syncBuffer
	h.vm.sshd.Program(".local/bin/devbox", func(args []string, stdin io.Reader, stdout, _ io.Writer) uint32 {
		switch {
		case args[0] == "busy":
			_, _ = io.WriteString(stdout, readContract(t, "busy.idle.json"))
		case args[0] == "nudge" && slices.Contains(args, "--tell"):
			_, _ = io.Copy(&told, stdin)
			_, _ = io.WriteString(stdout, `{"told":1,"v":1}`+"\n")
		case args[0] == "nudge":
			return 2
		}
		return 0
	})
	h.awake()
	h.askSize(1, "8GiB")
	<-h.gw.Sleep("test", false)
	want := "devbox shuts down now for its new size (4 CPUs, 8GiB of memory, 100GiB of disk): its terminals and agents end; DevRex starts it again\n"
	if told.String() != want {
		t.Errorf("the shells were told\n%q, want\n%q", told.String(), want)
	}
}
