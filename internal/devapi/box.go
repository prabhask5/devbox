package devapi

import "encoding/json"

// The agents, as every shape names them.
const (
	Claude   = "cc"
	Codex    = "cx"
	OpenCode = "oc"
	Plain    = "tm" // a terminal
)

// What a session does now.
const (
	Working = "run"
	Asking  = "need"
	Paused  = "sleep" // its plan's limit is reached
	Failed  = "fail"
	Idle    = "idle"
	Stopped = "stop" // its agent's program ended
)

// Piece is a part of a terminal's line, with a tone (dim, ok, ask, bad) or without: [text, tone].
type Piece [2]string

// MarshalJSON leaves an empty tone out.
func (p Piece) MarshalJSON() ([]byte, error) {
	if p[1] == "" {
		return json.Marshal([]string{p[0]})
	}
	return json.Marshal([]string{p[0], p[1]})
}

// Option is an answer an agent offers.
type Option struct {
	Label string `json:"label"`
	Note  string `json:"note,omitempty"`
}

// Question is one thing an agent asks.
type Question struct {
	Text    string   `json:"text"`
	Options []Option `json:"options"`
	Many    bool     `json:"many,omitempty"`
}

// Ask is what a session waits for.
type Ask struct {
	ID        string     `json:"id"`
	Questions []Question `json:"questions"`
	At        int64      `json:"at"`
	Stopped   bool       `json:"stopped,omitempty"`
}

// Session is one agent or terminal.
type Session struct {
	ID       string    `json:"id"`
	Agent    string    `json:"agent"`
	Title    string    `json:"title"`
	Place    string    `json:"place"`
	Note     string    `json:"note,omitempty"`
	State    string    `json:"state"`
	Status   string    `json:"status"`
	Started  int64     `json:"started"`
	Preview  [][]Piece `json:"preview"`
	Activity []int     `json:"activity"`
	Ask      *Ask      `json:"ask,omitempty"`
	Docs     []string  `json:"docs"`
	Doc      string    `json:"doc,omitempty"`
	Repo     string    `json:"repo,omitempty"`
	Branch   string    `json:"branch,omitempty"`
	Resumes  int64     `json:"resumes,omitempty"`
	Ended    int64     `json:"ended,omitempty"`
}

// Model is one an agent offers.
type Model struct {
	ID      string   `json:"id,omitempty"` // what the agent calls it, when that is not its name
	Name    string   `json:"name"`
	About   string   `json:"about"`
	Efforts []string `json:"efforts"`
}

// DiffLine is a line of a change: [op, text], the op "+", "-", " " or "@".
type DiffLine [2]string

// Tool is one step of an agent.
type Tool struct {
	ID      string     `json:"id"`
	Name    string     `json:"name"`
	Arg     string     `json:"arg"`
	Where   string     `json:"where,omitempty"` // github or mac, when not devbox
	Ms      *int64     `json:"ms,omitempty"`    // absent while it runs
	Said    string     `json:"said,omitempty"`
	Failed  bool       `json:"failed,omitempty"`
	Stopped bool       `json:"stopped,omitempty"`
	Diff    []DiffLine `json:"diff,omitempty"`
	Out     string     `json:"out,omitempty"` // the end of what it printed
	Doc     string     `json:"doc,omitempty"`
}

// Sub is an agent a session's agent started.
type Sub struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	Now   string `json:"now"`
	Since int64  `json:"since"`
	Ended int64  `json:"ended,omitempty"`
}

// Item is one thing in a chat. K says which: you, say, tools, subs, ask, shots, note, dead, comments or from.
type Item struct {
	ID        string   `json:"id"`
	K         string   `json:"k"`
	Text      string   `json:"text,omitempty"`
	Images    []string `json:"images,omitempty"`
	Streaming bool     `json:"streaming,omitempty"`
	Quiet     bool     `json:"quiet,omitempty"`
	Tools     []Tool   `json:"tools,omitempty"`
	Subs      []Sub    `json:"subs,omitempty"`
	Ask       *Ask     `json:"ask,omitempty"`
	Icon      string   `json:"icon,omitempty"` // note: stop or clock
	Agent     string   `json:"agent,omitempty"`
	At        int64    `json:"at,omitempty"`
	Count     int      `json:"count,omitempty"`
	Changed   int      `json:"changed,omitempty"`
	First     []Shot   `json:"first,omitempty"`
	Doc       string   `json:"doc,omitempty"`
	Texts     []string `json:"texts,omitempty"`
	Title     string   `json:"title,omitempty"`
	Lines     []string `json:"lines,omitempty"`
	Command   string   `json:"command,omitempty"`
}

// MarshalJSON writes what an item of its kind always has, empty or not.
func (i Item) MarshalJSON() ([]byte, error) {
	type plain Item
	data, err := json.Marshal(plain(i))
	if err != nil {
		return nil, err
	}
	var need map[string]any
	switch i.K {
	case "you", "say", "note", "dead":
		if i.Text == "" {
			need = map[string]any{"text": ""}
		}
	case "tools":
		if i.Tools == nil {
			need = map[string]any{"tools": []Tool{}}
		}
	case "shots":
		need = map[string]any{"count": i.Count, "changed": i.Changed}
		if i.First == nil {
			need["first"] = []Shot{}
		}
	}
	if need == nil {
		return data, nil
	}
	all := map[string]json.RawMessage{}
	if err := json.Unmarshal(data, &all); err != nil {
		return nil, err
	}
	for k, v := range need {
		all[k], _ = json.Marshal(v)
	}
	return json.Marshal(all)
}

// Todo is a line of an agent's list.
type Todo struct {
	Text  string `json:"text"`
	State string `json:"state"` // done, now or next
}

// Changed is a file a session changed.
type Changed struct {
	Path    string `json:"path"`
	Added   int    `json:"added"`
	Removed int    `json:"removed"`
	Fresh   bool   `json:"fresh"`
}

// Command is one an agent takes after "/".
type Command struct {
	Name  string `json:"name"`
	About string `json:"about"`
}

// Machine is one from GitHub, and the session it works for.
type Machine struct {
	ID      string `json:"id"`
	Session string `json:"session"`
	Title   string `json:"title"`
	System  string `json:"system"`
	CPUs    int    `json:"cpus,omitempty"`
	Memory  int64  `json:"memory,omitempty"`
	State   string `json:"state"` // starting or up
	Since   int64  `json:"since"`
}

// Shot is a picture of a screen.
type Shot struct {
	ID     string     `json:"id"`
	Name   string     `json:"name"`
	Src    string     `json:"src"`
	Phone  bool       `json:"phone"`
	Night  bool       `json:"night"`
	Engine string     `json:"engine"`
	Before string     `json:"before,omitempty"`
	Notes  []ShotNote `json:"notes"`
}

// ShotNote is a comment on a spot of a picture, in parts of its width and height.
type ShotNote struct {
	ID   string  `json:"id"`
	X    float64 `json:"x"`
	Y    float64 `json:"y"`
	Text string  `json:"text"`
	Sent bool    `json:"sent"`
}

// Shots are a session's pictures.
type Shots struct {
	Taken int64  `json:"taken"`
	List  []Shot `json:"list"`
}

// ShotsNow is what a chat says of them.
type ShotsNow struct {
	Count   int    `json:"count"`
	Changed int    `json:"changed"`
	First   []Shot `json:"first"`
}

// Chat is a session's conversation.
type Chat struct {
	Items    []Item    `json:"items"`
	Todos    []Todo    `json:"todos"`
	Files    []Changed `json:"files"`
	Model    string    `json:"model"`
	Effort   string    `json:"effort"`
	Models   []Model   `json:"models"`
	Commands []Command `json:"commands"`
	Shots    *ShotsNow `json:"shots,omitempty"`
	Machine  *Machine  `json:"machine,omitempty"`
}

// FileDiff is a changed file, line by line.
type FileDiff struct {
	Path    string     `json:"path"`
	Added   int        `json:"added"`
	Removed int        `json:"removed"`
	Lines   []DiffLine `json:"lines"`
}

// Closing is what closing a session loses, and what goes with it.
type Closing struct {
	Commits int      `json:"commits"`
	Files   int      `json:"files"`
	Repo    string   `json:"repo,omitempty"`
	Branch  string   `json:"branch,omitempty"`
	Pull    int      `json:"pull,omitempty"`
	Started []string `json:"started"`
}

// Ended is a closed session's card.
type Ended struct {
	ID      string `json:"id"`
	Agent   string `json:"agent"`
	Title   string `json:"title"`
	Summary string `json:"summary"`
	Ended   int64  `json:"ended"`
	Took    int64  `json:"took"`
	Files   int    `json:"files"`
	Tokens  int64  `json:"tokens"`
	Gone    bool   `json:"gone,omitempty"`
}

// Found is what @ and the palette find.
type Found struct {
	Kind  string `json:"kind"` // file, folder or doc
	Name  string `json:"name"`
	Where string `json:"where"`
	Value string `json:"value"`
}

// Start is what a new session is asked to be.
type Start struct {
	Agent  string   `json:"agent"`
	Text   string   `json:"text"`
	Images []string `json:"images,omitempty"`
	Repo   string   `json:"repo,omitempty"`
	Branch string   `json:"branch,omitempty"`
	Model  string   `json:"model,omitempty"`
	Effort string   `json:"effort,omitempty"`
	Plan   bool     `json:"plan,omitempty"`
	Doc    string   `json:"doc,omitempty"`  // it starts from this doc
	From   *From    `json:"from,omitempty"` // it starts from a pull request or a run
	Title  string   `json:"title,omitempty"`
}

// From is the pull request or run a session is started for, as its first item shows it.
type From struct {
	Title   string   `json:"title"`
	Lines   []string `json:"lines"`
	Command string   `json:"command,omitempty"`
}

// Schedule is a session that begins at a set time.
type Schedule struct {
	ID     string `json:"id"`
	Agent  string `json:"agent"`
	Title  string `json:"title"`
	Repeat string `json:"repeat"` // once, daily, weekdays or weekly
	At     string `json:"at"`     // hours and minutes in the user's own time zone
	Day    *int   `json:"day,omitempty"`
	On     bool   `json:"on"`
	Next   int64  `json:"next,omitempty"`
	Last   int64  `json:"last,omitempty"`
	Text   string `json:"text"`
	Repo   string `json:"repo,omitempty"`
	Model  string `json:"model,omitempty"`
	Effort string `json:"effort,omitempty"`
}
