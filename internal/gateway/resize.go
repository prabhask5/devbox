package gateway

import (
	"context"
	"encoding/json"
	"path/filepath"

	"github.com/prabhask5/devbox/internal/incus"
)

const (
	// resizeFile is the size `devbox up` asks for at the next sleep: root's, in the config
	// directory, so that nothing the gateway runs as can ask for one.
	resizeFile = "resize.json"
	// resizedFile is what became of the last one, in the gateway's state.
	resizedFile = "resized.json"
	// modeResized is how the sleep that gives the VM another size is told in the status: memory
	// that was saved cannot be restored into another size, so the VM is shut down for it.
	modeResized = "shutdown (new size)"
)

// resizeAsk is resize.json.
type resizeAsk struct {
	V     int        `json:"v"`
	Asked int64      `json:"asked"` // when, which tells one ask from the next
	Said  string     `json:"said"`  // the size in words: "4 CPUs, 8GiB of memory, 100GiB of disk"
	Size  incus.Size `json:"size"`
}

// resized is resized.json.
type resized struct {
	V     int    `json:"v"`
	Asked int64  `json:"asked"`
	Error string `json:"error,omitempty"`
}

// sizeAsked returns the size the VM is to have from its next sleep on, or nil. Each ask is tried
// once, whether it worked or not: a size Incus refuses would otherwise cost the VM its saved
// memory at every sleep.
func (g *Gateway) sizeAsked() *resizeAsk {
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, resizeFile))
	if err != nil {
		return nil
	}
	var ask resizeAsk
	if err := json.Unmarshal(data, &ask); err != nil || ask.V != 1 || ask.Size.CPU == "" || ask.Size.Memory == "" || ask.Size.RootName == "" || ask.Size.Root["path"] != "/" {
		g.log.Warn("resize: resize.json is not one this gateway reads", "error", err)
		return nil
	}
	var done resized
	g.readState(resizedFile, &done)
	if done.Asked == ask.Asked {
		return nil
	}
	return &ask
}

// resize gives the VM, which was just shut down, its new size.
func (g *Gateway) resize(ctx context.Context, client *incus.Client, ask *resizeAsk) {
	done := resized{V: 1, Asked: ask.Asked}
	err := client.Resize(ctx, ask.Size)
	g.mu.Lock()
	defer g.mu.Unlock()
	if err != nil {
		done.Error = err.Error()
		g.log.Warn("resize: Incus refused the new size", "size", ask.Said, "error", err)
		g.decide(DecisionResized, "the new size ("+ask.Said+") was not set: "+done.Error)
	} else {
		g.log.Info("resize: the devbox has its new size", "size", ask.Said)
		g.decide(DecisionResized, "the devbox has its new size: "+ask.Said)
	}
	g.writeState(resizedFile, done)
}

// resizeText is what a shell in the VM reads before it is shut down for its new size.
func resizeText(ask *resizeAsk) string {
	return "devbox shuts down now for its new size (" + ask.Said + "): its terminals and agents end; ssh devbox or the editor starts it again"
}

// resizeProblem is what health says of the last new size, or "": gone with the next ask, which
// has another time.
func (g *Gateway) resizeProblem() string {
	var done resized
	if g.readState(resizedFile, &done); done.Error == "" {
		return ""
	}
	var ask resizeAsk
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, resizeFile))
	if err != nil || json.Unmarshal(data, &ask) != nil || ask.Asked != done.Asked {
		return ""
	}
	return "the devbox's new size was not set: " + done.Error
}
