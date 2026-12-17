package pool_test

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"github.com/prabhask5/devbox/internal/pool"
	"github.com/prabhask5/devbox/tests/go/repo"
)

// TestCases runs the cases the CLI's measure runs too (tests/rust/tests/suite/pool.rs), so that the
// gateway and `devbox status` never say different things of one pool.
func TestCases(t *testing.T) {
	data, err := os.ReadFile(filepath.Join(repo.Root(t), "tests/fixtures/pool/cases.json"))
	if err != nil {
		t.Fatal(err)
	}
	var fixture struct {
		Cases []struct {
			Name  string `json:"name"`
			Input struct {
				pool.Input
				Need   uint64 `json:"need"`
				WasLow bool   `json:"was_low"`
			} `json:"input"`
			Expect struct {
				Free  uint64     `json:"free"`
				Known pool.Known `json:"known"`
				Cap   string     `json:"cap"`
				Low   bool       `json:"low"`
				Fits  bool       `json:"fits"`
			} `json:"expect"`
		} `json:"cases"`
	}
	if err := json.Unmarshal(data, &fixture); err != nil {
		t.Fatal(err)
	}
	if len(fixture.Cases) < 20 {
		t.Fatalf("only %d cases", len(fixture.Cases))
	}
	for _, c := range fixture.Cases {
		t.Run(c.Name, func(t *testing.T) {
			space := pool.Measure(c.Input.Input)
			if space.Free != c.Expect.Free || space.Known != c.Expect.Known || space.Cap != c.Expect.Cap {
				t.Errorf("measure: free %d known %s cap %q, want %d %s %q", space.Free, space.Known, space.Cap, c.Expect.Free, c.Expect.Known, c.Expect.Cap)
			}
			if low := space.Low(c.Input.Need, c.Input.WasLow); low != c.Expect.Low {
				t.Errorf("low: %v, want %v", low, c.Expect.Low)
			}
			if fits := space.Fits(c.Input.Need); fits != c.Expect.Fits {
				t.Errorf("fits: %v, want %v", fits, c.Expect.Fits)
			}
		})
	}
}
