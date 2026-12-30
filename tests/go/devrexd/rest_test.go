package devrexd_test

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"image"
	"image/color"
	"image/png"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/devrexd"
)

// line is a page's own connection to a terminal.
type line struct {
	h     *harness
	ws    *websocket.Conn
	ended chan struct{}
	text  func() string
}

func (h *harness) terminal(id, size string) *line {
	h.t.Helper()
	ctx, stop := context.WithCancel(context.Background())
	h.t.Cleanup(stop)
	ws, _, err := websocket.Dial(ctx, "ws://devrexd/sessions/"+id+"/terminal?"+size, &websocket.DialOptions{HTTPClient: h.http})
	if err != nil {
		h.t.Fatal(err)
	}
	ws.SetReadLimit(1 << 26)
	l := &line{h: h, ws: ws, ended: make(chan struct{})}
	var buf bytes.Buffer
	lock := make(chan struct{}, 1)
	l.text = func() string { lock <- struct{}{}; defer func() { <-lock }(); return buf.String() }
	go func() {
		for {
			kind, data, err := ws.Read(ctx)
			if err != nil {
				return
			}
			if kind == websocket.MessageText {
				if strings.Contains(string(data), "ended") {
					close(l.ended)
				}
				continue
			}
			lock <- struct{}{}
			if data[0] == 1 {
				buf.Reset() // the whole screen again
			}
			buf.Write(data[1:])
			<-lock
		}
	}()
	return l
}

func (l *line) types(text string) {
	l.h.t.Helper()
	if err := l.ws.Write(context.Background(), websocket.MessageBinary, []byte(text)); err != nil {
		l.h.t.Fatal(err)
	}
}

func TestAPlainTerminal(t *testing.T) {
	h := start(t)
	id := h.begin(devapi.Start{Agent: devapi.Plain})
	h.until("its terminal", 10e9, func() bool {
		return h.call(http.MethodGet, "sessions/"+id, nil, nil) == nil && h.session(id).Note == "bash"
	})
	l := h.terminal(id, "cols=100&rows=30")
	l.types("stty size; echo it''works\r")
	h.until("its output", 10e9, func() bool { return strings.Contains(l.text(), "itworks") && strings.Contains(l.text(), "30 100") })
	// It lives on without a page, and a page that comes sees what is there.
	_ = l.ws.Close(websocket.StatusNormalClosure, "")
	again := h.terminal(id, "cols=80&rows=20")
	h.until("what was there", 10e9, func() bool { return strings.Contains(again.text(), "itworks") })
	// Whoever types has the size.
	other := h.terminal(id, "cols=60&rows=15")
	other.types("stty size\r")
	h.until("the other's size", 10e9, func() bool { return strings.Contains(other.text(), "15 60") })
	again.types("clear; stty size\r")
	h.until("the first one's size", 10e9, func() bool { return strings.Contains(again.text(), "20 80") })
	again.types("cd /tmp && sleep 30\r")
	h.until("what runs", 10e9, func() bool {
		s := h.session(id)
		return s.State == devapi.Working && s.Status == "Running sleep" && s.Title == "/tmp"
	})
	h.until("typing to count", 10e9, func() bool {
		h.mu.Lock()
		defer h.mu.Unlock()
		return slices.ContainsFunc(h.events, func(e devapi.Event) bool { return e.Kind == "typed" })
	})
	// opencode's npm package names its Linux program so; nobody has to read it.
	again.types("\x03cd " + t.TempDir() + " && cp $(command -v sleep) nap.exe && ./nap.exe 30\r")
	h.until("a program's name", 10e9, func() bool { return h.session(id).Status == "Running nap" })
	again.types("\x03")
	again.types("exit\r")
	select {
	case <-again.ended:
	case <-time.After(10 * time.Second):
		t.Fatal("the page was not told that the shell ended")
	}
	h.until("it to go from the list", 10e9, func() bool { return h.call(http.MethodGet, "sessions/"+id, nil, nil) != nil })
}

// A lot of output while a page comes: the page ends with exactly what is on the terminal.
func TestAPageComesToABusyTerminal(t *testing.T) {
	h := start(t)
	id := h.begin(devapi.Start{Agent: devapi.Plain})
	h.until("its terminal", 10e9, func() bool { return h.session(id).Note == "bash" })
	first := h.terminal(id, "cols=100&rows=30")
	first.types("PS1='$ '; for i in $(seq 1 4000); do echo line-$i-end; [ $((i % 100)) = 0 ] && sleep .02; done\r")
	time.Sleep(200 * time.Millisecond)
	late := h.terminal(id, "cols=100&rows=30")
	h.until("the end", 20e9, func() bool { return strings.Contains(late.text(), "line-4000-end") })
	time.Sleep(600 * time.Millisecond)
	text := late.text()
	for _, want := range []string{"line-1-end", "line-2000-end", "line-3999-end", "line-4000-end"} {
		if n := strings.Count(text, want); n != 1 {
			t.Errorf("%s is there %d times", want, n)
		}
	}
}

func TestWhatIsNotThereIsSaidAsEverythingElse(t *testing.T) {
	h := start(t)
	for _, at := range [][2]string{{"GET", "sessions/x/nowhere"}, {"PATCH", "sessions"}, {"PUT", "agents"}} {
		if err := h.call(at[0], at[1], map[string]string{}, nil); err == nil || !strings.Contains(err.Error(), "There is nothing at this address.") {
			t.Errorf("%s %s: %v", at[0], at[1], err)
		}
	}
}

func TestTwoSessionsDoNotNoticeEachOther(t *testing.T) {
	h := start(t)
	a := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "write a.txt one\nsay done"})
	b := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "write a.txt two\nsay done"})
	// Four more with the same words, at the same moment: each has a branch of its own.
	var same []string
	for range 4 {
		same = append(same, h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say hi"}))
	}
	branches := map[string]bool{}
	for _, id := range same {
		branches[h.stands(id, devapi.Idle).Branch] = true
	}
	if len(branches) != 4 {
		t.Errorf("their branches: %v", branches)
	}
	one, two := h.stands(a, devapi.Idle), h.stands(b, devapi.Idle)
	if one.Branch == two.Branch {
		t.Errorf("both work on %s", one.Branch)
	}
	for id, want := range map[string]string{a: "one\n", b: "two\n"} {
		data, err := os.ReadFile(filepath.Join(h.home, "work", id[:8], "app", "a.txt"))
		if err != nil || string(data) != want {
			t.Errorf("a.txt of %s: %q, %v", id[:8], data, err)
		}
	}
	if out := command(t, filepath.Join(h.home, "code", "app"), "git", "status", "--porcelain"); out != "" {
		t.Errorf("the shared checkout changed: %s", out)
	}
	// Two on one branch, as asked for.
	c := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Branch: one.Branch, Text: "say hi"})
	if s := h.stands(c, devapi.Idle); s.Branch != one.Branch {
		t.Errorf("it is on %s", s.Branch)
	}
	var all []string
	h.must(http.MethodGet, "repos/app/branches", nil, &all)
	if !slices.Contains(all, "main") || !slices.Contains(all, one.Branch) || slices.Contains(all, "HEAD") {
		t.Errorf("branches: %v", all)
	}
}

func TestWhatASessionChangedAndLoses(t *testing.T) {
	h := start(t)
	id := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "edit README.md app App\nwrite artifacts/new.md hello\nrun git add -A && git commit -qm Work\nwrite left.txt x\nsay done"})
	h.stands(id, devapi.Idle)
	var got struct {
		Files  []devapi.FileDiff `json:"files"`
		Pushed bool              `json:"pushed"`
	}
	h.must(http.MethodGet, "sessions/"+id+"/changes", nil, &got)
	names := []string{}
	for _, f := range got.Files {
		names = append(names, f.Path)
	}
	if !slices.Equal(names, []string{"README.md", "artifacts/new.md", "left.txt"}) || got.Pushed {
		t.Fatalf("changes: %+v", got)
	}
	if lines := got.Files[0].Lines; len(lines) != 3 || lines[1] != (devapi.DiffLine{"-", "# app"}) || lines[2] != (devapi.DiffLine{"+", "# App"}) {
		t.Errorf("the edited file: %v", lines)
	}
	if lines := got.Files[2].Lines; len(lines) != 1 || lines[0] != (devapi.DiffLine{"+", "x"}) {
		t.Errorf("the file git does not know: %v", lines)
	}
	var lost devapi.Closing
	h.must(http.MethodGet, "sessions/"+id+"/closing", nil, &lost)
	if lost.Commits != 1 || lost.Files != 1 {
		t.Errorf("closing would lose %+v", lost)
	}
	var found []devapi.Found
	h.must(http.MethodGet, "find?session="+id+"&q=new", nil, &found)
	if len(found) == 0 || found[0].Kind != "file" || found[0].Value != "@artifacts/new.md" || found[0].Where != "artifacts" {
		t.Errorf("find: %+v", found)
	}
	branch := h.session(id).Branch
	h.must(http.MethodDelete, "sessions/"+id, nil, nil)
	repo := filepath.Join(h.home, "code", "app")
	h.until("its branch to go", 20e9, func() bool { return !strings.Contains(command(t, repo, "git", "branch", "--list"), branch) })
	var ids []string
	h.must(http.MethodGet, "history?q="+url.QueryEscape("artifacts/new hello"), nil, &ids)
	h.must(http.MethodGet, "history?q="+url.QueryEscape("README.md commit"), nil, &ids)
	if !slices.Equal(ids, []string{id}) {
		t.Errorf("the search found %v", ids)
	}
	// It goes on from the history, with a new copy.
	h.must(http.MethodPost, "sessions/"+id+"/resume", nil, nil)
	h.stands(id, devapi.Idle)
	h.send(id, "m9", "say Back again")
	h.until("the answer", 20e9, func() bool { return said(h.chat(id), "say", "Back again") })
	if c := h.chat(id); !said(c, "say", "done") {
		t.Errorf("it forgot what came before:\n%s", c)
	}
}

// networks notes who gets which network, and takes one away only when it is told to.
type networks struct {
	devrexd.Shared
	mu   sync.Mutex
	made []int
	drop chan struct{}
}

func (w *networks) Make(_ context.Context, n int) error {
	w.mu.Lock()
	defer w.mu.Unlock()
	w.made = append(w.made, n)
	return nil
}

func (w *networks) Drop(ctx context.Context, _ int) error {
	select {
	case <-w.drop:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

// What a closed session made goes a while after it. One begun meanwhile gets nothing of it, and the
// closed one goes on only when nothing is taken from under it any more.
func TestASessionBeginsWhileAnotherIsTakenAway(t *testing.T) {
	h := start(t)
	h.close()
	w := &networks{drop: make(chan struct{})}
	h.o.World = w
	h.open()
	first := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say One"})
	h.stands(first, devapi.Idle)
	h.must(http.MethodDelete, "sessions/"+first, nil, nil)
	second := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say Two"})
	h.stands(second, devapi.Idle)
	w.mu.Lock()
	made := slices.Clone(w.made)
	w.mu.Unlock()
	if !slices.Equal(made, []int{1, 2}) {
		t.Errorf("the networks: %v", made)
	}
	h.must(http.MethodPost, "sessions/"+first+"/resume", nil, nil)
	time.Sleep(time.Second)
	if state := h.session(first).State; state != devapi.Working {
		t.Errorf("it went on before all of it was gone: %s", state)
	}
	close(w.drop)
	h.stands(first, devapi.Idle)
	h.send(first, "m2", "write here.txt with yes\nsay Again")
	h.until("the answer", 20e9, func() bool { return said(h.chat(first), "say", "Again") })
	third := h.begin(devapi.Start{Agent: devapi.Claude, Text: "say Three"})
	h.stands(third, devapi.Idle)
	w.mu.Lock()
	defer w.mu.Unlock()
	if !slices.Equal(w.made, []int{1, 2, 1, 3}) {
		t.Errorf("the networks: %v", w.made)
	}
}

func drawn(c color.Color) string {
	m := image.NewRGBA(image.Rect(0, 0, 390, 844))
	for i := range 390 * 844 {
		m.Set(i%390, i/390, c)
	}
	var b bytes.Buffer
	_ = png.Encode(&b, m)
	return b.String()
}

func TestPictures(t *testing.T) {
	h := start(t)
	id := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say hi"})
	h.stands(id, devapi.Idle)
	h.write("one.png", drawn(color.White))
	h.write("two.png", drawn(color.Black))
	shoot := func(file string) {
		h.must(http.MethodPost, "sessions/"+id+"/shots", map[string]any{"shots": []any{map[string]any{"file": filepath.Join(h.home, file), "name": "Library", "night": true, "engine": "WebKit"}}}, nil)
	}
	var all devapi.Shots
	shoot("one.png")
	shoot("one.png")
	h.must(http.MethodGet, "sessions/"+id+"/screens", nil, &all)
	if len(all.List) != 1 || !all.List[0].Phone || all.List[0].Before != "" {
		t.Fatalf("the same picture twice: %+v", all)
	}
	first := all.List[0].Src
	shoot("two.png")
	h.must(http.MethodGet, "sessions/"+id+"/screens", nil, &all)
	if len(all.List) != 1 || all.List[0].Before != first {
		t.Errorf("one that looks different: %+v", all)
	}
	resp, err := h.http.Get("http://devrexd" + strings.TrimPrefix(all.List[0].Src, "/api/v1"))
	if err != nil || resp.StatusCode != http.StatusOK || resp.Header.Get("Content-Type") != "image/png" {
		t.Errorf("the picture: %v %v", resp, err)
	}
	_ = resp.Body.Close()
	h.must(http.MethodPost, "sessions/"+id+"/screens/"+all.List[0].ID+"/comments", map[string]any{"id": "n1", "x": 0.5, "y": 0.25, "text": "say Too dark"}, nil)
	h.must(http.MethodPost, "sessions/"+id+"/screens/send", nil, nil)
	h.must(http.MethodGet, "sessions/"+id+"/screens", nil, &all)
	if n := all.List[0].Notes; len(n) != 1 || !n[0].Sent || n[0].X != 0.5 {
		t.Errorf("the comment: %+v", n)
	}
	h.until("the answer", 10e9, func() bool { return said(h.chat(id), "say", "Too dark") })
	c := h.chat(id)
	if i := slices.IndexFunc(c.Items, func(i devapi.Item) bool { return strings.Contains(i.Text, "I commented") }); i >= 0 {
		t.Errorf("the comments are there twice:\n%s", c)
	}
	if c.Shots == nil || c.Shots.Count != 1 || !slices.ContainsFunc(c.Items, func(i devapi.Item) bool { return i.K == "comments" && slices.Equal(i.Texts, []string{"say Too dark"}) }) {
		t.Errorf("the chat: %+v\n%s", c.Shots, c)
	}
}

func TestAPictureInAMessage(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: "say hi"})
		h.stands(id, devapi.Idle)
		resp, err := h.http.Post("http://devrexd/uploads?name="+url.QueryEscape("my shot.png"), "image/png", strings.NewReader(drawn(color.White)))
		if err != nil {
			t.Fatal(err)
		}
		var up struct {
			ID string `json:"id"`
		}
		_ = json.NewDecoder(resp.Body).Decode(&up)
		_ = resp.Body.Close()
		if !strings.HasSuffix(up.ID, "-my-shot.png") {
			t.Fatalf("uploaded as %q", up.ID)
		}
		src := "/api/v1/uploads/" + up.ID
		h.must(http.MethodPost, "sessions/"+id+"/messages", map[string]any{"id": "m2", "text": "say I see it", "images": []string{src}}, nil)
		defer func() {
			if t.Failed() {
				t.Logf("%s\n%s", h.chat(id), h.screen(id))
			}
		}()
		// What the model says is there as it streams, a moment before the agent wrote down the message.
		h.until("the message and its answer", 20e9, func() bool { c := h.chat(id); return said(c, "say", "I see it") && said(c, "you", "I see it") })
		var mine *devapi.Item
		for _, i := range h.chat(id).Items {
			if i.ID == "m2" {
				mine = &i
			}
		}
		if mine == nil || mine.Text != "say I see it" || !slices.Equal(mine.Images, []string{src}) {
			t.Errorf("the message: %+v\n%s", mine, h.chat(id))
		}
		if real {
			want := base64.StdEncoding.EncodeToString([]byte("\x89PNG"))[:5]
			seen := false
			for _, r := range h.model.Seen() {
				data, _ := json.Marshal(r.Body)
				seen = seen || strings.Contains(string(data), want)
			}
			if !seen {
				t.Error("the model never got the picture")
			}
		}
	})
}

// Artifacts

type docView struct {
	ID       string           `json:"id"`
	Title    string           `json:"title"`
	Markdown string           `json:"markdown"`
	Writing  string           `json:"writing"`
	Comments int              `json:"comments"`
	Kept     []string         `json:"kept"`
	Blocks   []map[string]any `json:"blocks"`
	Notes    []struct {
		ID, State, Answer string
	} `json:"comments_"`
	Versions []struct {
		N    int
		By   string
		Note string
	} `json:"versions"`
	Sessions []struct{ ID string } `json:"sessions"`
}

func TestAnArtifactIsStartedByTheNameItIsGiven(t *testing.T) {
	h := start(t)
	for _, c := range []struct {
		sent any
		want string
	}{{nil, "Untitled"}, {map[string]string{"title": " Sign-in rules "}, "Sign-in rules"}, {map[string]string{"title": ""}, "Untitled 2"}} {
		var made struct{ ID string }
		h.must(http.MethodPost, "artifacts", c.sent, &made)
		if got := h.artifact(made.ID); got.Title != c.want || !strings.HasPrefix(got.Markdown, "# "+c.want+"\n") {
			t.Errorf("sent %v: %q\n%s", c.sent, got.Title, got.Markdown)
		}
	}

	// There is a line under the name to write in, and what is written there is a part of it.
	got := h.artifact("untitled")
	if len(got.Blocks) != 2 || got.Blocks[1]["md"] != "" {
		t.Fatalf("nothing to write in: %v", got.Blocks)
	}
	line, _ := got.Blocks[1]["id"].(string)
	h.must(http.MethodPut, "artifacts/untitled/blocks/"+line, map[string]string{"markdown": "Something."}, nil)
	if got = h.artifact("untitled"); got.Title != "Untitled" || strings.Join(strings.Fields(got.Markdown), " ") != "# Untitled Something." {
		t.Errorf("%q\n%s", got.Title, got.Markdown)
	}
}

func (h *harness) artifact(id string) docView {
	h.t.Helper()
	var d docView
	h.must(http.MethodGet, "artifacts/"+id, nil, &d)
	return d
}

func TestADocFromAnAgent(t *testing.T) {
	each(t, func(t *testing.T, agent string) {
		h := start(t)
		id := h.begin(devapi.Start{Agent: agent, Repo: "app", Text: `run printf '## Goal\n\nMake it fast.\n\n## Steps\n\n- [ ] Measure\n- [ ] Fix\n' | devbox artifact new Speed plan` + "\nsay Wrote it"})
		h.stands(id, devapi.Idle)
		s := h.session(id)
		if s.Artifact != "speed-plan" {
			t.Fatalf("no artifact opens beside the session: %+v\n%s", s, h.chat(id))
		}
		d := h.artifact("speed-plan")
		if d.Title != "Speed plan" || len(d.Blocks) != 6 || d.Blocks[4]["t"] != "task" || d.Versions[0].By != agent || d.Versions[0].Note != "First draft" || len(d.Sessions) != 1 {
			t.Fatalf("the artifact: %+v", d)
		}
		// The user comments; the agent changes it and closes the comment.
		goal := d.Blocks[2]["id"]
		h.must(http.MethodPost, "artifacts/speed-plan/comments", map[string]any{"id": "c1", "block": goal, "words": "fast", "text": "How fast?"}, nil)
		if n := h.artifact("speed-plan").Notes; len(n) != 1 || n[0].State != "draft" {
			t.Errorf("a comment waits to be sent: %+v", n)
		}
		h.must(http.MethodPost, "artifacts/speed-plan/comments/send", map[string]string{"to": id}, nil)
		h.stands(id, devapi.Idle)
		if c := h.chat(id); strings.Count(c.String(), "How fast?") != 1 || strings.Contains(c.String(), "I commented") {
			t.Errorf("the comment in the chat:\n%s", c)
		}
		h.send(id, "m2", `run devbox artifact edit speed-plan --old 'Make it fast.' --new 'Make it 120 fps.' && devbox artifact resolve speed-plan c1 --note 'Said how fast'`+"\nsay Changed it")
		h.until("the change", 60e9, func() bool { return said(h.chat(id), "say", "Changed it") })
		// The agent's own record has the message by now, and it is still one.
		if c := h.chat(id); strings.Count(c.String(), `"How fast?"`) != 1 {
			t.Errorf("the comment in the chat, later:\n%s", c)
		}
		d = h.artifact("speed-plan")
		if !strings.Contains(d.Markdown, "Make it 120 fps.") || d.Blocks[2]["id"] != goal || len(d.Versions) != 2 || d.Versions[1].Note != "Edited Goal" || d.Notes[0].State != "done" || d.Notes[0].Answer != "Said how fast" {
			t.Errorf("after the change: %+v", d)
		}
	})
}

func (h *harness) cli(args ...string) (string, error) {
	h.t.Helper()
	cmd := exec.Command(filepath.Join(h.home, ".local/bin/devbox"), args...)
	cmd.Env = []string{"DEVREXD_SOCKET=" + h.o.Socket, "PATH=" + os.Getenv("PATH")}
	cmd.Stdin = strings.NewReader("")
	out, err := cmd.CombinedOutput()
	return string(out), err
}

func (h *harness) makeDoc(name, text string) {
	h.t.Helper()
	h.must(http.MethodPost, "artifact/new", map[string]string{"name": name, "text": text}, nil)
}

// Two write in one artifact at once: nothing of the user's is lost, and the agent is told.
func TestTheElementSomebodyIsInIsTheirs(t *testing.T) {
	h := start(t)
	h.makeDoc("Rules", "# Rules\n\nOne.\n\nTwo.\n\nThree.\n")
	d := h.artifact("rules")
	one := d.Blocks[1]["id"].(string)
	h.must(http.MethodPut, "artifacts/rules/blocks/"+one, map[string]string{"markdown": "One, as I say it."}, nil)
	out, err := h.cli("artifact", "edit", "rules", "--old", "Two.", "--new", "Two, changed.")
	if err != nil || !strings.Contains(out, "Changed") {
		t.Fatalf("another element: %v %s", err, out)
	}
	var said struct{ Text string }
	h.must(http.MethodPost, "artifact/edit", map[string]any{"name": "rules", "text": "# Rules\n\nOne, by the agent.\n\nTwo, again.\n\nThree.\n\nFour.\n"}, &said)
	if !strings.Contains(said.Text, "One, as I say it.") {
		t.Errorf("the agent was not told: %s", said.Text)
	}
	d = h.artifact("rules")
	if d.Markdown != "# Rules\n\nOne, as I say it.\n\nTwo, again.\n\nThree.\n\nFour.\n" || !slices.Equal(d.Kept, []string{one}) {
		t.Errorf("the artifact: %+v", d)
	}
	if out, err := h.cli("artifact", "edit", "rules", "--old", "not there", "--new", "x"); err == nil || !strings.Contains(out, "Read it again") {
		t.Errorf("a passage that is not there: %v %s", err, out)
	}
	if out, err := h.cli("artifact", "new", "Rules"); err == nil || !strings.Contains(out, "already") {
		t.Errorf("a name in use: %v %s", err, out)
	}
}

func TestADocOnThePage(t *testing.T) {
	h := start(t)
	h.makeDoc("List", "# List\n\n- [ ] Milk\n- [x] Bread\n  - fresh\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```mermaid\ngraph LR\n  A[Phone] --> B[Gateway]:::g\n```\n\n```go\nx := 1\n\ny := 2\n```\n")
	d := h.artifact("list")
	kinds := []string{}
	for _, b := range d.Blocks {
		kinds = append(kinds, b["t"].(string))
	}
	if !slices.Equal(kinds, []string{"h1", "task", "task", "li", "table", "drawing", "code"}) {
		t.Fatalf("its elements: %v", kinds)
	}
	was := d.Markdown
	milk := d.Blocks[1]["id"].(string)
	h.must(http.MethodPut, "artifacts/list/blocks/"+milk, map[string]bool{"done": true}, nil)
	d = h.artifact("list")
	if d.Markdown != strings.Replace(was, "- [ ] Milk", "- [x] Milk", 1) {
		t.Errorf("a tick changed more than itself:\n%s", d.Markdown)
	}
	// Enter in the middle of an element makes two.
	h.must(http.MethodPut, "artifacts/list/blocks/"+milk, map[string]string{"markdown": "- [x] Milk\n- [ ] Eggs"}, nil)
	d = h.artifact("list")
	if d.Blocks[1]["id"] != milk || d.Blocks[2]["md"] != "Eggs" || !strings.Contains(d.Markdown, "- [x] Milk\n- [ ] Eggs\n- [x] Bread\n  - fresh\n\n|") {
		t.Errorf("two elements of one:\n%s", d.Markdown)
	}
	h.must(http.MethodPatch, "artifacts/list", map[string]string{"title": "Shopping"}, nil)
	if d = h.artifact("list"); d.Title != "Shopping" || !strings.HasPrefix(d.Markdown, "# Shopping\n") {
		t.Errorf("renamed: %+v", d)
	}
	// What the user types within a few minutes is one version for each place; an old one comes back
	// on top.
	n := len(d.Versions)
	h.must(http.MethodPost, "artifacts/list/versions/1/restore", nil, nil)
	if d = h.artifact("list"); d.Markdown != was || d.Versions[len(d.Versions)-1].Note != "Version 1 again" || len(d.Versions) != n+1 {
		t.Errorf("version 1 again: %+v", d.Versions)
	}
	var old docView
	h.must(http.MethodGet, "artifacts/list/versions/2", nil, &old)
	if !strings.Contains(old.Markdown, "[x] Milk") {
		t.Errorf("version 2: %s", old.Markdown)
	}
	h.must(http.MethodDelete, "artifacts/list", nil, nil)
	var all struct{ List, Bin []docView }
	h.must(http.MethodGet, "artifacts", nil, &all)
	if len(all.List) != 0 || len(all.Bin) != 1 {
		t.Errorf("after deleting it: %+v", all)
	}
	h.must(http.MethodPost, "artifacts/list/restore", nil, nil)
	// Changed without devrexd: it shows, and its elements are the same ones.
	milk = h.artifact("list").Blocks[1]["id"].(string)
	path := filepath.Join(h.home, "artifacts", "list.md")
	data, _ := os.ReadFile(path)
	h.write("artifacts/list.md", "Something first.\n\n"+string(data))
	h.until("the change", 10e9, func() bool { return strings.HasPrefix(h.artifact("list").Markdown, "Something first.") })
	if d = h.artifact("list"); d.Blocks[2]["id"] != milk {
		t.Errorf("its elements have new names: %v", d.Blocks)
	}
}

// Artifacts go to GitHub by themselves, and a new devbox has them again.
func TestDocsAreKeptOnGitHub(t *testing.T) {
	h := start(t)
	far := filepath.Join(h.home, "github", "artifacts.git")
	command(t, h.home, "git", "init", "-q", "--bare", "-b", "main", far)
	h.until("its repository", 10e9, func() bool {
		return exec.Command("git", "-C", filepath.Join(h.home, "artifacts"), "rev-parse", "--git-dir").Run() == nil
	})
	command(t, filepath.Join(h.home, "artifacts"), "git", "remote", "add", "origin", far)
	h.makeDoc("Kept", "# Kept\n\nWords.\n")
	h.until("GitHub to have it", 20e9, func() bool {
		out, err := exec.Command("git", "-C", far, "show", "main:kept.md").Output()
		return err == nil && string(out) == "# Kept\n\nWords.\n"
	})
	var repos struct {
		Artifacts *struct {
			Name    string
			Waiting int
		} `json:"artifactsRepo"`
	}
	h.until("nothing to wait", 10e9, func() bool {
		h.must(http.MethodGet, "repos", nil, &repos)
		return repos.Artifacts != nil && repos.Artifacts.Waiting == 0
	})
	// Somebody changes the repository there, and what is written here goes there all the same.
	desk := filepath.Join(h.home, "desk")
	command(t, h.home, "git", "clone", "-q", far, desk)
	h.write("desk/LICENSE", "Free\n")
	command(t, desk, "git", "add", "LICENSE")
	command(t, desk, "git", "-c", "user.name=Dev", "-c", "user.email=dev@example.com", "commit", "-qm", "A licence")
	command(t, desk, "git", "push", "-q", "origin", "HEAD:main")
	h.makeDoc("Next", "# Next\n")
	h.until("GitHub to have both", 20e9, func() bool {
		out, err := exec.Command("git", "-C", far, "ls-tree", "--name-only", "main").Output()
		return err == nil && strings.Contains(string(out), "LICENSE") && strings.Contains(string(out), "next.md")
	})
	// GitHub is not there for a while.
	if err := os.Rename(far, far+".away"); err != nil {
		t.Fatal(err)
	}
	h.makeDoc("Later", "# Later\n")
	var all struct {
		List    []docView
		Waiting int
	}
	h.until("the page to say so", 20e9, func() bool { h.must(http.MethodGet, "artifacts", nil, &all); return all.Waiting > 0 })
	if err := os.Rename(far+".away", far); err != nil {
		t.Fatal(err)
	}
	h.close()
	other := start(t)
	other.until("its repository", 10e9, func() bool {
		return exec.Command("git", "-C", filepath.Join(other.home, "artifacts"), "rev-parse", "--git-dir").Run() == nil
	})
	other.close()
	command(t, filepath.Join(other.home, "artifacts"), "git", "remote", "add", "origin", far)
	command(t, filepath.Join(other.home, "artifacts"), "git", "fetch", "-q", "origin")
	command(t, filepath.Join(other.home, "artifacts"), "git", "reset", "-q", "--hard", "origin/main")
	other.open()
	if d := other.artifact("kept"); d.Title != "Kept" || d.Versions[0].Note != "First draft" {
		t.Errorf("the artifact on the new devbox: %+v", d)
	}
}

// The repository on GitHub may have a beginning of its own (somebody made it there, with a licence).
func TestDocsJoinARepositoryThatHasAHistory(t *testing.T) {
	h := start(t)
	far, desk := filepath.Join(h.home, "github", "artifacts.git"), filepath.Join(h.home, "desk")
	command(t, h.home, "git", "init", "-q", "--bare", "-b", "main", far)
	command(t, h.home, "git", "clone", "-q", far, desk)
	h.write("desk/LICENSE", "Free\n")
	command(t, desk, "git", "add", "LICENSE")
	command(t, desk, "git", "-c", "user.name=Dev", "-c", "user.email=dev@example.com", "commit", "-qm", "A licence")
	command(t, desk, "git", "push", "-q", "origin", "HEAD:main")
	h.makeDoc("Kept", "# Kept\n")
	h.until("its repository", 10e9, func() bool {
		return exec.Command("git", "-C", filepath.Join(h.home, "artifacts"), "rev-parse", "HEAD").Run() == nil
	})
	command(t, filepath.Join(h.home, "artifacts"), "git", "remote", "add", "origin", far)
	h.makeDoc("Next", "# Next\n")
	h.until("GitHub to have all of it", 20e9, func() bool {
		out, err := exec.Command("git", "-C", far, "ls-tree", "--name-only", "main").Output()
		return err == nil && strings.Contains(string(out), "LICENSE") && strings.Contains(string(out), "kept.md") && strings.Contains(string(out), "next.md")
	})
}

// A connection is one sign-in for every agent, and no agent has its key.
func TestAConnection(t *testing.T) {
	h := start(t)
	var keys []string
	mux := http.NewServeMux()
	far := httptest.NewServer(mux)
	defer far.Close()
	mux.HandleFunc("/mcp", func(w http.ResponseWriter, r *http.Request) {
		key := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
		if key != "FAKE-access-2" {
			w.Header().Set("WWW-Authenticate", `Bearer resource_metadata="`+far.URL+`/meta"`)
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		keys = append(keys, key)
		w.Header().Set("Content-Type", "text/event-stream")
		w.Header().Set("Mcp-Session-Id", "s1")
		var m struct {
			ID     json.RawMessage
			Method string
		}
		_ = json.NewDecoder(r.Body).Decode(&m)
		_, _ = w.Write([]byte("event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":" + string(m.ID) + ",\"result\":{\"method\":\"" + m.Method + "\",\"session\":\"" + r.Header.Get("Mcp-Session-Id") + "\"}}\n\n"))
	})
	answer := func(path string, v any) {
		mux.HandleFunc(path, func(w http.ResponseWriter, _ *http.Request) { _ = json.NewEncoder(w).Encode(v) })
	}
	answer("/meta", map[string]any{"authorization_servers": []string{far.URL}, "scopes_supported": []string{"read"}})
	answer("/.well-known/oauth-authorization-server", map[string]string{"authorization_endpoint": far.URL + "/authorize", "token_endpoint": far.URL + "/token", "registration_endpoint": far.URL + "/register"})
	answer("/register", map[string]string{"client_id": "devrex-1"})
	mux.HandleFunc("/token", func(w http.ResponseWriter, r *http.Request) {
		_ = r.ParseForm()
		n := map[string]string{"authorization_code": "1", "refresh_token": "2"}[r.Form.Get("grant_type")]
		if r.Form.Get("client_id") != "devrex-1" || n == "1" && (r.Form.Get("code") != "the-code" || r.Form.Get("code_verifier") == "") {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"access_token": "FAKE-access-" + n, "refresh_token": "FAKE-refresh", "expires_in": 3600})
	})
	req, _ := http.NewRequest(http.MethodPost, "http://devrexd/connections", strings.NewReader(`{"address":{"address":"`+far.URL+`/mcp","name":"Notes"}}`))
	req.Header.Set("X-Devbox-Origin", "https://dev.example.com")
	resp, err := h.http.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	var made struct{ ID, URL string }
	_ = json.NewDecoder(resp.Body).Decode(&made)
	_ = resp.Body.Close()
	page, _ := url.Parse(made.URL)
	q := page.Query()
	if page.Path != "/authorize" || q.Get("redirect_uri") != "https://dev.example.com/api/v1/connections/back" || q.Get("scope") != "read" || q.Get("code_challenge_method") != "S256" {
		t.Fatalf("its sign-in page: %s", made.URL)
	}
	h.http.CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }
	if back, err := h.http.Get("http://devrexd/connections/back?code=x&state=unknown"); err != nil || back.Header.Get("Location") != "/settings/connections?refused" {
		t.Errorf("a sign-in nobody began: %v %v", back, err)
	}
	back, err := h.http.Get("http://devrexd/connections/back?code=the-code&state=" + url.QueryEscape(q.Get("state")))
	if err != nil || back.StatusCode != http.StatusSeeOther {
		t.Fatalf("back from it: %v %v", back, err)
	}
	_ = back.Body.Close()
	h.program("gh", "exit 0")
	var all []map[string]string
	h.must(http.MethodGet, "connections", nil, &all)
	if len(all) != 2 || all[1]["name"] != "Notes" || all[1]["state"] != "in" {
		t.Errorf("connections: %v", all)
	}
	// As an agent runs it: its first key is refused, and a new one is asked for by itself.
	cmd := exec.Command(filepath.Join(h.home, ".local/bin/devbox"), "mcp", made.ID)
	cmd.Env = []string{"DEVREXD_SOCKET=" + h.o.Socket}
	cmd.Stdin = strings.NewReader("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n")
	out, err := cmd.Output()
	if err != nil || !strings.Contains(string(out), `{"jsonrpc":"2.0","id":1,"result":{"method":"initialize","session":""}}`) || !strings.Contains(string(out), `{"jsonrpc":"2.0","id":2,"result":{"method":"tools/list","session":"s1"}}`) {
		t.Errorf("what the agent got: %v\n%s", err, out)
	}
	info, err := os.Stat(filepath.Join(h.home, "data", "connections.json"))
	if err != nil || info.Mode().Perm() != 0o600 {
		t.Errorf("the keys' file: %v %v", info, err)
	}
	id := h.begin(devapi.Start{Agent: devapi.Claude, Repo: "app", Text: "say hi"})
	h.stands(id, devapi.Idle)
	plan, _ := os.ReadFile(filepath.Join(h.home, "state", "sessions", id, "start.json"))
	if !strings.Contains(string(plan), `\"notes\"`) || strings.Contains(string(plan), "FAKE-access") {
		t.Errorf("what the agent is told: %s", plan)
	}
}
