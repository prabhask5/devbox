// Package devapi is what DevRex's API says: the shapes its pages read, written by the gateway
// and by devrexd. The app's side is web/devrex/src/types.ts; the fixtures in
// tests/fixtures/devapi hold the two together. Times are milliseconds since 1970, sizes bytes.
//
// It only ever grows: a field, an event or a word that a reader does not know is left out by it.
package devapi

import (
	"encoding/json"
	"net/http"
)

// Version is the part of every path that says which API this is.
const Version = "/api/v1"

// Problem is every answer that is not what was asked for: a code for programs, a sentence for a
// person.
type Problem struct {
	Code string `json:"code"`
	Text string `json:"text"`
}

// Error makes a refusal an error, with its sentence.
func (p *Problem) Error() string { return p.Text }

// Said is an answer that is words for a terminal.
type Said struct {
	Text string `json:"text"`
}

// The codes a page acts on.
const (
	CodeSignIn       = "sign-in"       // nobody is signed in here
	CodeAsleep       = "asleep"        // devbox sleeps, and only a person wakes it
	CodeLine         = "line"          // devbox did not answer
	CodeGone         = "gone"          // it is not there (any more)
	CodeRefused      = "refused"       // asked for, and not done
	CodeWrong        = "wrong"         // the request does not make sense
	CodeLocked       = "locked"        // too many wrong tries
	CodeNotConnected = "not-connected" // no standards dashboard is connected
	CodeNotDashboard = "not-dashboard" // that address is not a standards dashboard
	CodeDashboard    = "dashboard"     // the dashboard did not answer
	CodeRex          = "rex"           // Rex speaks an API devbox was not tested with
)

// Write answers with JSON.
func Write(w http.ResponseWriter, code int, v any) {
	body, err := json.Marshal(v)
	if err != nil {
		http.Error(w, "not writable", http.StatusInternalServerError)
		return
	}
	h := w.Header()
	h.Set("Content-Type", "application/json")
	if h.Get("Cache-Control") == "" {
		h.Set("Cache-Control", "no-store")
	}
	w.WriteHeader(code)
	_, _ = w.Write(append(body, '\n'))
}

// Refuse answers with a problem.
func Refuse(w http.ResponseWriter, status int, code, text string) {
	Write(w, status, Problem{Code: code, Text: text})
}

// Power is whether devbox is there, and what it does on the way.
type Power struct {
	State    string    `json:"state"` // asleep, stopped, waking, awake, stopping or unknown
	Since    int64     `json:"since"`
	Why      string    `json:"why,omitempty"`    // what it went to sleep for: "with nothing running"
	Wake     *Wake     `json:"wake,omitempty"`   // the wake under way, or the one that failed
	Down     *Down     `json:"down,omitempty"`   // the sleep under way
	Sleeps   int64     `json:"sleeps,omitempty"` // the warning: it sleeps at this time unless somebody is there
	Mismatch *Mismatch `json:"mismatch,omitempty"`
}

// Mismatch is a Rex that speaks an API DevRex was not tested with.
type Mismatch struct {
	Speaks int `json:"speaks"`
	Tested int `json:"tested"`
}

// Wake is a wake in its five phases: the VM, its memory, Rex, DevRex, the repositories.
type Wake struct {
	Began  int64      `json:"began"`
	Phase  int        `json:"phase"` // the one it is in, 0 to 4; 5 when all are done
	Part   float64    `json:"part"`  // how far that is by the last wakes, 0 to 1
	Took   []int64    `json:"took"`  // what each finished phase took
	Usual  int64      `json:"usual"`
	Each   []int64    `json:"each"` // what each phase usually takes
	Repos  []RepoSync `json:"repos"`
	Error  string     `json:"error,omitempty"`
	Detail string     `json:"detail,omitempty"`
}

// RepoSync is one repository of a wake's sync.
type RepoSync struct {
	Name    string  `json:"name"`
	State   string  `json:"state"` // wait, get, ok or fail
	Part    float64 `json:"part"`
	Commits int     `json:"commits"`
}

// Down is a sleep: upkeep, saving its memory, stopped.
type Down struct {
	Phase  int     `json:"phase"`
	Part   float64 `json:"part"`
	Upkeep int64   `json:"upkeep,omitempty"`
	Saved  int64   `json:"saved"`
	Total  int64   `json:"total"`
	Usual  int64   `json:"usual,omitempty"` // what the save took the last time
	Left   int64   `json:"left"`
	Again  bool    `json:"again"` // it wakes again right after
}

// PowerNote is a sleep, a wake or a sleep called off, and what caused it.
type PowerNote struct {
	At   int64  `json:"at"`
	What string `json:"what"` // awake, woke, slept or off
	Text string `json:"text"`
	Why  string `json:"why"`
}

// Gate is what stands before the app when somebody is not in it.
type Gate struct {
	Is      string `json:"is"` // setup, out, first or removed
	Passkey bool   `json:"passkey,omitempty"`
	PIN     bool   `json:"pin,omitempty"`
	Locked  int64  `json:"locked,omitempty"` // the PIN is locked until then
	Phone   string `json:"phone,omitempty"`  // first: the link that brings another device in
	Step    int    `json:"step,omitempty"`
}

// Me is who asks.
type Me struct {
	Gate    *Gate  `json:"gate,omitempty"` // nil: signed in
	Device  string `json:"device,omitempty"`
	Version string `json:"version"`
}

// Device is one that is signed in, or a passkey.
type Device struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	How  string `json:"how"`
	Here bool   `json:"here"`
	Seen int64  `json:"seen"`
}

// Event is one thing that changed, numbered in one sequence for every client.
type Event struct {
	N    int64           `json:"n"`
	Kind string          `json:"k"` // power, session, doc, …; ready, beat and reset are the line's own
	V    json.RawMessage `json:"v,omitempty"`
}
