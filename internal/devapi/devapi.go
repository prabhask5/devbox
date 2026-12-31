// Package devapi is what DevRex's API says: the shapes its pages read, written by the gateway
// and by devrexd. The app's side is web/devrex/src/types.ts; the fixtures in
// tests/fixtures/devapi hold the two together. Times are milliseconds since 1970, sizes bytes.
//
// It only ever grows: a field, an event or a word that a reader does not know is left out by it.
package devapi

import (
	"encoding/json"
	"net/http"
	"strconv"
	"time"
)

// Version is the part of every path that says which API this is.
const Version = "/api/v1"

// Problem is every answer that is not what was asked for: a code for programs, a sentence for a
// person. On the wire it is {"error": {"code": …, "message": …}}.
type Problem struct {
	Code  string
	Text  string
	Wrong *bool // with CodeWait, for a token's passcode: whether it was looked at, and wrong
}

type wire struct {
	Error struct {
		Code    string `json:"code"`
		Message string `json:"message"`
		Wrong   *bool  `json:"wrong,omitempty"`
	} `json:"error"`
}

// MarshalJSON writes the one shape every error has.
func (p Problem) MarshalJSON() ([]byte, error) {
	var w wire
	w.Error.Code, w.Error.Message, w.Error.Wrong = p.Code, p.Text, p.Wrong
	return json.Marshal(w)
}

// UnmarshalJSON reads it; what is no error leaves the code empty.
func (p *Problem) UnmarshalJSON(data []byte) error {
	var w wire
	if err := json.Unmarshal(data, &w); err != nil {
		return err
	}
	p.Code, p.Text, p.Wrong = w.Error.Code, w.Error.Message, w.Error.Wrong
	return nil
}

// Error makes a refusal an error, with its sentence.
func (p *Problem) Error() string { return p.Text }

// Said is an answer that is words for a terminal.
type Said struct {
	Text string `json:"text"`
}

// The codes a page acts on.
const (
	CodeSignIn  = "sign-in" // nobody is signed in here
	CodeAsleep  = "asleep"  // devbox sleeps, and only a person wakes it
	CodeLine    = "line"    // devbox did not answer
	CodeGone    = "gone"    // it is not there (any more)
	CodeRefused = "refused" // asked for, and not done
	CodeWrong   = "wrong"   // the request does not make sense
	CodeWait    = "wait"    // too many wrong tries: Retry-After says how long
	CodeRex     = "rex"     // Rex speaks an API devbox was not tested with

	// A token's, which may do some things only with the passcode in that very request.
	CodeNeedsProof    = "needs_proof"
	CodeWrongPasscode = "wrong_passcode"
	CodeNoPasscode    = "no_passcode"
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

// Refuse answers with a problem. A status that means "later" says when.
func Refuse(w http.ResponseWriter, status int, code, text string) {
	if h := w.Header(); h.Get("Retry-After") == "" && (status == http.StatusTooManyRequests || status == http.StatusServiceUnavailable) {
		h.Set("Retry-After", "5")
	}
	Write(w, status, Problem{Code: code, Text: text})
}

// RefuseFor is [Refuse] for something that is done again after a while.
func RefuseFor(w http.ResponseWriter, status int, code, text string, after time.Duration) {
	w.Header().Set("Retry-After", strconv.Itoa(max(1, int((after+time.Second-1)/time.Second))))
	Refuse(w, status, code, text)
}

// Waits refuses a token's passcode while everybody waits, and says whether this one was looked at.
func Waits(w http.ResponseWriter, text string, wait time.Duration, wrong bool) {
	w.Header().Set("Retry-After", strconv.Itoa(max(1, int((wait+time.Second-1)/time.Second))))
	Write(w, http.StatusTooManyRequests, Problem{Code: CodeWait, Text: text, Wrong: &wrong})
}

// Power is whether devbox is there, and what it does on the way.
type Power struct {
	State    string    `json:"state"` // asleep, stopped, waking, awake, stopping or unknown
	Since    int64     `json:"since"`
	Why      string    `json:"why,omitempty"`    // what it went to sleep for: "with nothing running"
	Wake     *Wake     `json:"wake,omitempty"`   // the wake under way, or the one that failed
	Down     *Down     `json:"down,omitempty"`   // the sleep under way
	Sleeps   int64     `json:"sleeps,omitempty"` // the warning: it sleeps at this time unless somebody is there
	After    int64     `json:"after,omitempty"`  // how long nothing runs before it sleeps, in ms; 0 when it never does by itself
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
	Is       string `json:"is"`                 // setup, out, first or removed
	Passkey  bool   `json:"passkey,omitempty"`  // there is one that works at this address
	Passcode bool   `json:"passcode,omitempty"` // there is one
	Digits   int    `json:"digits,omitempty"`   // how many it has: the last one sends it
	Wait     int64  `json:"wait,omitempty"`     // seconds until a passcode is looked at again
}

// Me is who asks.
type Me struct {
	Gate    *Gate  `json:"gate,omitempty"` // nil: signed in
	Device  string `json:"device,omitempty"`
	Choose  bool   `json:"choose,omitempty"` // there is no passcode yet, and nobody was asked for one
	Version string `json:"version"`
}

// Instance is what anybody may know of this DevRex.
type Instance struct {
	Name       string   `json:"name"`
	Version    string   `json:"version"`
	APIVersion int      `json:"api_version"`
	Configured bool     `json:"configured"` // somebody can sign in
	Power      string   `json:"power"`      // whether devbox is there: Power's state
	PushKey    string   `json:"push_key"`   // what an iPhone app names to its relay: only who signs with it reaches the phone
	Proof      []string `json:"proof"`      // what a token may send for what it may not do alone
}

// Device is one that is signed in.
type Device struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	How  string `json:"how"` // its browser, and what it came in with
	Kind string `json:"kind"`
	Here bool   `json:"here"`
	Seen int64  `json:"seen"`
	// Rings: notifications go to it.
	Rings bool `json:"rings"`
}

// Passkey is one of the user's.
type Passkey struct {
	ID   string `json:"id"`
	Name string `json:"name"` // what it was made on
	Made int64  `json:"made"`
	Seen int64  `json:"seen"`
}

// Token opens the API for a program: the iPhone app, a script.
type Token struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	Start string `json:"start"` // how it begins, to tell one from another
	Made  int64  `json:"made"`
	Seen  int64  `json:"seen,omitempty"` // when it was last used; 0: never
	Rings bool   `json:"rings"`          // notifications go to the iPhone of its app
	This  bool   `json:"this"`           // whoever asks
}

// NewToken is one that was just made: the only time all of it is shown.
type NewToken struct {
	Token
	Secret string `json:"token"`
	URL    string `json:"url"` // the address it is for
}

// Event is one thing that changed, numbered in one sequence for every client.
type Event struct {
	N    int64           `json:"n"`
	Kind string          `json:"k"` // power, session, artifact, …
	V    json.RawMessage `json:"v,omitempty"`
}

// Change is an event as the live stream says it: with the paths of this API that answer something
// else now.
type Change struct {
	Event
	Names []string `json:"names"`
}

// Ready is how the stream begins, after what was missed.
type Ready struct {
	N     int64  `json:"n"`     // the last number: `?after=` it, to get what comes later
	Line  string `json:"line"`  // this stream, for `PUT live/{line}`
	Again bool   `json:"again"` // what was missed is not known any more: read again what is shown
}
