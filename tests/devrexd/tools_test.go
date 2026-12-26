//go:build agents

package devrexd_test

import (
	"encoding/json"
	"testing"

	"github.com/prabhask5/devbox/internal/devapi"
)

func TestShowTools(t *testing.T) {
	h := start(t)
	id := h.begin(devapi.Start{Agent: devapi.Codex, Repo: "app", Text: "say hi"})
	h.stands(id, devapi.Idle)
	for _, r := range h.model.Seen() {
		tools, _ := r.Body["tools"].([]any)
		for _, x := range tools {
			m := x.(map[string]any)
			d, _ := json.Marshal(m)
			t.Logf("%v %v %.300s", m["type"], m["name"], d)
		}
	}
}
