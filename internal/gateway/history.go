package gateway

import (
	"encoding/json"
	"path/filepath"
	"slices"
	"strings"
)

// Files in the state directory.
const (
	historyFile  = "history.json"
	lastStopFile = "last-stop.json"
	trafficFile  = "traffic.json"
)

const (
	historyKept    = 100 // wakes kept in history.json
	historySampled = 10  // wakes of one kind an estimate is the median of
	trafficKept    = 60  // minutes kept in traffic.json
)

// wakeRecord is one successful wake in history.json. A phase that was skipped has no duration.
type wakeRecord struct {
	Kind   WakeKind            `json:"kind"`
	At     int64               `json:"at"`    // when it was requested, Unix ms
	Total  int64               `json:"total"` // ms from request to ready
	Phases map[WakePhaseID]int `json:"phases"`
}

// trafficMinute is the client bytes of one activity bucket in traffic.json.
type trafficMinute struct {
	At    int64 `json:"at"` // end of the bucket, Unix ms
	Bytes int64 `json:"bytes"`
}

// phaseOrder is the steps a wake records, in order. The time spent waiting for maintenance is
// not a measure of a wake.
var phaseOrder = []WakePhaseID{StepStart, StepRex, StepCode, StepSync}

// defaultETA is what a wake is expected to take before there is history, in ms. The start of a
// restore (9.4 to 10 s) and of a cold boot (11.4 s) were measured on the owner's server
// (ARCHITECTURE.md § Outside programs).
var defaultETA = map[WakeKind]PhaseDurations{
	WakeRestore: {Start: 10000, Rex: 500, Code: 1000, Sync: 8000, SSH: 1000},
	WakeCold:    {Start: 11500, Rex: 2000, Code: 4000, Sync: 10000, SSH: 1000},
	WakeAttach:  {Start: 0, Rex: 500, Code: 3000, Sync: 0, SSH: 1000},
}

// estimate returns the expected duration of each phase for a kind of wake: the median of the
// last recorded wakes of that kind, or the default for a phase none of them recorded.
func estimate(history []wakeRecord, kind WakeKind) WakeEstimate {
	var same []wakeRecord
	for _, record := range history {
		if record.Kind == kind {
			same = append(same, record)
		}
	}
	if len(same) > historySampled {
		same = same[len(same)-historySampled:]
	}
	phases := defaultETA[kind]
	for _, target := range []struct {
		id  WakePhaseID
		out *int
	}{{StepStart, &phases.Start}, {StepRex, &phases.Rex}, {StepCode, &phases.Code}, {StepSync, &phases.Sync}, {StepSSH, &phases.SSH}} {
		var durations []int
		for _, record := range same {
			if d, ok := record.Phases[target.id]; ok {
				durations = append(durations, d)
			}
		}
		if len(durations) > 0 {
			*target.out = median(durations)
		}
	}
	return WakeEstimate{Phases: phases, Samples: len(same)}
}

func median(values []int) int {
	sorted := slices.Sorted(slices.Values(values))
	mid := len(sorted) / 2
	if len(sorted)%2 == 1 {
		return sorted[mid]
	}
	return (sorted[mid-1] + sorted[mid]) / 2
}

// loadState reads what earlier runs left in the state directory. Missing or unreadable files
// mean a fresh start.
func (g *Gateway) loadState() {
	g.mu.Lock()
	defer g.mu.Unlock()
	g.readState(historyFile, &g.history)
	g.readState(lastStopFile, &g.lastStop)
	g.readState(trafficFile, &g.traffic)
	g.readState(decisionsFile, &g.decisions)
	// A history an older gateway kept called an agent that the sleep froze "cut": it was never
	// stopped, and went on after the wake.
	for i := range g.decisions {
		if d := &g.decisions[i]; d.Kind == "cut" {
			d.Kind = DecisionFrozen
			if agents, ok := strings.CutPrefix(d.Text, "cut mid-turn by the sleep: "); ok {
				d.Text = frozenText(strings.Split(agents, ", "))
			}
		}
	}
}

func (g *Gateway) readState(name string, into any) {
	data, err := g.fs.ReadFile(filepath.Join(g.opt.StateDir, name))
	if err != nil {
		return
	}
	if err := json.Unmarshal(data, into); err != nil {
		g.log.Warn("ignoring unreadable state file", "file", name, "error", err)
	}
}

func (g *Gateway) writeState(name string, value any) {
	data, err := json.MarshalIndent(value, "", " ")
	if err == nil {
		err = g.fs.WriteFile(filepath.Join(g.opt.StateDir, name), append(data, '\n'), 0o644)
	}
	if err != nil {
		g.log.Warn("state file not written", "file", name, "error", err)
	}
}
