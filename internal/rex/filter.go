package rex

import (
	"bytes"
	"encoding/json"
	"strconv"
)

// Note is what Rex says about a terminal in the middle of its output.
type Note struct {
	Type    string `json:"type"` // resize, theme or child_exited
	Columns int    `json:"cols"`
	Rows    int    `json:"rows"`
	Exit    int    `json:"exit_code"`
}

// Filter takes the snapshot in front of a terminal's stream, which only Ghostty's own emulator
// reads, and Rex's own messages out of the output.
type Filter struct {
	mark    []byte // ESC _ rex1 ; nonce ;
	started bool   // the snapshot has passed
	held    []byte // what may be the beginning of a mark, or a message that isn't whole yet
}

// NewFilter is one for a connection's nonce.
func NewFilter(nonce uint64) *Filter {
	return &Filter{mark: []byte("\x1b_rex1;" + strconv.FormatUint(nonce, 10) + ";")}
}

var over = []byte("\x1b\\")

// Feed takes the next bytes in, and gives the output that is certain.
func (f *Filter) Feed(data []byte) (out []byte, notes []Note) {
	f.held = append(f.held, data...)
	for {
		i := bytes.Index(f.held, f.mark)
		if i < 0 {
			// The end may be the beginning of a mark.
			keep := 0
			for n := min(len(f.mark)-1, len(f.held)); n > 0; n-- {
				if bytes.HasPrefix(f.mark, f.held[len(f.held)-n:]) {
					keep = n
					break
				}
			}
			if cut := len(f.held) - keep; f.started {
				out = append(out, f.held[:cut]...)
				f.held = append([]byte(nil), f.held[cut:]...)
			} else {
				f.held = append([]byte(nil), f.held[cut:]...)
			}
			return out, notes
		}
		end := bytes.Index(f.held[i+len(f.mark):], over)
		if f.started {
			out = append(out, f.held[:i]...)
		}
		if end < 0 {
			// Whatever comes before a message that isn't whole yet has been given.
			f.held = append([]byte(nil), f.held[i:]...)
			return out, notes
		}
		var n Note
		if json.Unmarshal(f.held[i+len(f.mark):i+len(f.mark)+end], &n) == nil {
			notes = append(notes, n)
		}
		f.started = true
		f.held = append([]byte(nil), f.held[i+len(f.mark)+end+len(over):]...)
	}
}
